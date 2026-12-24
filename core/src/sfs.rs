//! Decoder for the SmartFoxServer 2X binary messages on the game's socket.
//!
//! Frame: flags byte, big-endian length (2 bytes, or 4 with the long flag), then one serialized object, possibly
//! compressed. Ported from lastz-beepboop's `sfs.py`; see lastz-capture/docs/PROTOCOL.md.

use anyhow::{bail, Context, Result};
use base64::Engine;
use hmac::{Hmac, Mac};
use serde_json::{Map, Value};
use std::io::Read;

const BINARY: u8 = 0x80;
const ENCRYPTED: u8 = 0x40;
const COMPRESSED: u8 = 0x20;
const LONG: u8 = 0x08;
const MAX_INFLATED: u64 = 64 << 20;
const MAX_DEPTH: usize = 64;

/// A game message: the command name and its parameters.
#[derive(Debug, Clone)]
pub struct Message {
    pub cmd: String,
    pub params: Value,
}

/// `Ok(None)` when more bytes are needed; otherwise header length and payload length.
pub fn frame(buf: &[u8]) -> Result<Option<(usize, usize)>> {
    let Some(&flags) = buf.first() else { return Ok(None) };
    if flags & BINARY == 0 {
        bail!("not a message start");
    }
    let head = if flags & LONG != 0 { 5 } else { 3 };
    if buf.len() < head {
        return Ok(None);
    }
    let len = buf[1..head].iter().fold(0usize, |n, &b| n << 8 | b as usize);
    if len as u64 > MAX_INFLATED {
        bail!("implausible length");
    }
    Ok((buf.len() >= head + len).then_some((head, len)))
}

pub fn decode(flags: u8, payload: &[u8], key: &[u8]) -> Result<Value> {
    if flags & ENCRYPTED != 0 {
        bail!("message is encrypted");
    }
    if flags & COMPRESSED != 0 {
        object(&decompress(payload, key)?)
    } else {
        object(payload)
    }
}

/// The game command in a decoded object, or `None` for system traffic such as pings.
pub fn message(mut obj: Value) -> Option<Message> {
    if obj.get("c")?.as_i64()? != 1 {
        return None;
    }
    let mut p = obj.get_mut("p")?.take();
    let cmd = p.get("c")?.as_str()?.to_string();
    let params = p.get_mut("p").map(Value::take).unwrap_or(Value::Null);
    Some(Message { cmd, params })
}

fn decompress(payload: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if payload.first() == Some(&0x78) {
        let mut out = Vec::new();
        if flate2::read::ZlibDecoder::new(payload).take(MAX_INFLATED).read_to_end(&mut out).is_ok() {
            return Ok(out);
        }
    }
    if key.is_empty() {
        bail!("the decoder key is not set");
    }
    // "ApsZstdV1": nonce, then a zstd frame without its magic whose first 128 bytes are XORed with an HMAC keystream.
    if payload.len() < 8 {
        bail!("compressed payload too short");
    }
    let (nonce, body) = payload.split_at(8);
    let mut data = body.to_vec();
    for (i, block) in data.chunks_mut(32).take(4).enumerate() {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("any key length works");
        mac.update(nonce);
        mac.update(&(i as u32).to_be_bytes());
        for (b, k) in block.iter_mut().zip(mac.finalize().into_bytes()) {
            *b ^= k;
        }
    }
    const MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];
    if !data.starts_with(&MAGIC) {
        data.splice(0..0, MAGIC);
    }
    let mut out = Vec::new();
    zstd::stream::read::Decoder::new(&data[..])?
        .take(MAX_INFLATED)
        .read_to_end(&mut out)
        .context("could not decompress (did a game update change the decoder key?)")?;
    Ok(out)
}

fn object(buf: &[u8]) -> Result<Value> {
    let mut r = Reader { b: buf };
    if r.u8()? != 18 {
        bail!("payload is not an object");
    }
    r.body(0)
}

struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.b.len() {
            bail!("message is truncated");
        }
        let (a, rest) = self.b.split_at(n);
        self.b = rest;
        Ok(a)
    }
    fn arr<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("length checked"))
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.arr::<1>()?[0])
    }
    fn u16(&mut self) -> Result<usize> {
        Ok(u16::from_be_bytes(self.arr()?) as usize)
    }
    fn len32(&mut self) -> Result<usize> {
        usize::try_from(i32::from_be_bytes(self.arr()?)).context("negative length")
    }
    fn text(&mut self, n: usize) -> Result<String> {
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn utf(&mut self) -> Result<String> {
        let n = self.u16()?;
        self.text(n)
    }

    fn list(&mut self, element: u8, depth: usize) -> Result<Value> {
        let n = self.u16()?;
        (0..n).map(|_| self.value(element, depth)).collect::<Result<Vec<_>>>().map(Value::Array)
    }

    fn body(&mut self, depth: usize) -> Result<Value> {
        let mut m = Map::new();
        for _ in 0..self.u16()? {
            let k = self.utf()?;
            let t = self.u8()?;
            m.insert(k, self.value(t, depth + 1)?);
        }
        Ok(Value::Object(m))
    }

    fn value(&mut self, t: u8, depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            bail!("nested too deeply");
        }
        Ok(match t {
            0 => Value::Null,
            1 => (self.u8()? != 0).into(),
            2 => (self.u8()? as i8).into(),
            3 => i16::from_be_bytes(self.arr()?).into(),
            4 => i32::from_be_bytes(self.arr()?).into(),
            5 => i64::from_be_bytes(self.arr()?).into(),
            6 => f32::from_be_bytes(self.arr()?).into(),
            7 => f64::from_be_bytes(self.arr()?).into(),
            8 => self.utf()?.into(),
            9 => self.list(1, depth)?,
            10 => {
                let n = self.len32()?;
                let raw = self.take(n)?;
                match object(raw) {
                    Ok(v) if depth < 8 => v,
                    _ => base64::engine::general_purpose::STANDARD.encode(raw).into(),
                }
            }
            11..=16 => self.list(t - 8, depth)?,
            17 => {
                let n = self.u16()?;
                let mut v = Vec::new();
                for _ in 0..n {
                    let t = self.u8()?;
                    v.push(self.value(t, depth + 1)?);
                }
                Value::Array(v)
            }
            18 | 19 => self.body(depth)?,
            20 => {
                let n = self.len32()?;
                self.text(n)?.into()
            }
            _ => bail!("unknown value type {t}"),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn s(v: &str) -> Vec<u8> {
        let mut o = (v.len() as u16).to_be_bytes().to_vec();
        o.extend(v.as_bytes());
        o
    }
    fn field(k: &str, t: u8, v: &[u8]) -> Vec<u8> {
        [s(k), vec![t], v.to_vec()].concat()
    }
    fn obj(fields: &[Vec<u8>]) -> Vec<u8> {
        [(fields.len() as u16).to_be_bytes().to_vec(), fields.concat()].concat()
    }

    /// `{c:1, a:13, p:{c:cmd, p:{n: value}}}` as the server would send it.
    pub fn packet(cmd: &str, n: i32) -> Vec<u8> {
        let inner = obj(&[field("n", 4, &n.to_be_bytes())]);
        let p = obj(&[field("c", 8, &s(cmd)), field("p", 18, &inner)]);
        let body = [vec![18], obj(&[field("c", 2, &[1]), field("a", 3, &[0, 13]), field("p", 18, &p)])].concat();
        [vec![0x80], (body.len() as u16).to_be_bytes().to_vec(), body].concat()
    }

    #[test]
    fn decodes_a_message() {
        let p = packet("train.data", -7);
        let (h, n) = frame(&p).unwrap().unwrap();
        let m = message(decode(p[0], &p[h..h + n], b"").unwrap()).unwrap();
        assert_eq!((m.cmd.as_str(), m.params["n"].as_i64()), ("train.data", Some(-7)));
        assert!(frame(&p[..p.len() - 1]).unwrap().is_none());
        assert!(frame(b"\x01\x02").is_err());
    }

    #[test]
    fn undoes_the_keyed_compression() {
        let plain = &packet("a", 5)[3..];
        let (key, nonce) = (b"test key", b"12345678");
        let mut z = zstd::encode_all(plain, 3).unwrap()[4..].to_vec();
        for (i, block) in z.chunks_mut(32).take(4).enumerate() {
            let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).unwrap();
            mac.update(nonce);
            mac.update(&(i as u32).to_be_bytes());
            block.iter_mut().zip(mac.finalize().into_bytes()).for_each(|(b, k)| *b ^= k);
        }
        let payload = [nonce.to_vec(), z].concat();
        assert_eq!(message(decode(0xa0, &payload, key).unwrap()).unwrap().params["n"], 5);
        assert!(decode(0xa0, &payload, b"wrong").is_err());
    }

    #[test]
    fn hostile_lengths_do_not_panic() {
        for b in [&b"\x12\xff\xff"[..], b"\x12\x00\x01\x00\x01a\x0a\xff\xff\xff\xff", b"\x12\x00\x01\x00\x01a\x63", b""] {
            assert!(object(b).is_err());
        }
    }
}

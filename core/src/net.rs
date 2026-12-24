//! tcpdump's output stream → TCP segments → game messages.

use crate::sfs::{self, Message};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, HashMap};

/// Feed bytes from `tcpdump -w -`; get back complete server messages.
#[derive(Default)]
pub struct Decoder {
    key: Vec<u8>,
    buf: Vec<u8>,
    pcap: Option<Pcap>,
    flows: HashMap<Flow, Half>,
    pub failed: u64,
    pub last_error: Option<String>,
}

#[derive(Clone, Copy)]
struct Pcap {
    big_endian: bool,
    link: u32,
}

type Flow = ([u8; 16], u16, [u8; 16], u16);

impl Decoder {
    pub fn new(key: &str) -> Self {
        Self { key: key.trim().as_bytes().to_vec(), ..Default::default() }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Result<Vec<Message>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut pos = 0;
        if self.pcap.is_none() {
            if self.buf.len() < 24 {
                return Ok(out);
            }
            let big_endian = match self.buf[..4] {
                [0xd4, 0xc3, 0xb2, 0xa1] | [0x4d, 0x3c, 0xb2, 0xa1] => false,
                [0xa1, 0xb2, 0xc3, 0xd4] | [0xa1, 0xb2, 0x3c, 0x4d] => true,
                _ => bail!("the emulator's tcpdump did not start: {}", String::from_utf8_lossy(&self.buf[..24])),
            };
            self.pcap = Some(Pcap { big_endian, link: u32_at(&self.buf, 20, big_endian) & 0xffff });
            pos = 24;
        }
        let pcap = self.pcap.expect("set above");
        while self.buf.len() >= pos + 16 {
            let len = u32_at(&self.buf, pos + 8, pcap.big_endian) as usize;
            if len > 1 << 20 {
                bail!("capture stream is damaged");
            }
            if self.buf.len() < pos + 16 + len {
                break;
            }
            if let Some(seg) = segment(&self.buf[pos + 16..pos + 16 + len], pcap.link) {
                // Server to client only: game servers sit on 8100 + state, clients on high ports.
                if (8101..=12000).contains(&seg.flow.1) && !(8101..=12000).contains(&seg.flow.3) {
                    let half = self.flows.entry(seg.flow).or_default();
                    half.push(seg.seq, seg.syn, seg.data);
                    half.drain(&self.key, &mut out, &mut self.failed, &mut self.last_error);
                }
            }
            pos += 16 + len;
        }
        self.buf.drain(..pos);
        Ok(out)
    }
}

fn u32_at(b: &[u8], i: usize, big: bool) -> u32 {
    let a: [u8; 4] = b[i..i + 4].try_into().expect("4 bytes");
    if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) }
}

struct Segment<'a> {
    flow: Flow,
    seq: u32,
    syn: bool,
    data: &'a [u8],
}

fn segment(frame: &[u8], link: u32) -> Option<Segment<'_>> {
    let ip = frame.get(match link {
        276 => 20,     // Linux "any" device, v2
        113 => 16,     // Linux "any" device, v1
        1 => 14,       // Ethernet
        101 | 12 => 0, // raw IP
        _ => return None,
    }..)?;
    let (src, dst, tcp) = match ip.first()? >> 4 {
        4 => {
            let head = (ip[0] & 0xf) as usize * 4;
            let total = u16::from_be_bytes(ip.get(2..4)?.try_into().ok()?) as usize;
            if *ip.get(9)? != 6 {
                return None;
            }
            let mapped = |b: &[u8]| {
                let mut a = [0u8; 16];
                a[10..12].fill(0xff);
                a[12..].copy_from_slice(b);
                a
            };
            (mapped(ip.get(12..16)?), mapped(ip.get(16..20)?), ip.get(head..total.min(ip.len()))?)
        }
        6 => {
            let len = u16::from_be_bytes(ip.get(4..6)?.try_into().ok()?) as usize;
            if *ip.get(6)? != 6 {
                return None;
            }
            (ip.get(8..24)?.try_into().ok()?, ip.get(24..40)?.try_into().ok()?, ip.get(40..(40 + len).min(ip.len()))?)
        }
        _ => return None,
    };
    let port = |i: usize| Some(u16::from_be_bytes(tcp.get(i..i + 2)?.try_into().ok()?));
    Some(Segment {
        flow: (src, port(0)?, dst, port(2)?),
        seq: u32::from_be_bytes(tcp.get(4..8)?.try_into().ok()?),
        syn: tcp.get(13)? & 2 != 0,
        data: tcp.get((tcp.get(12)? >> 4) as usize * 4..)?,
    })
}

/// One direction of a TCP connection, put back in order.
#[derive(Default)]
struct Half {
    next: Option<u32>,
    early: BTreeMap<u32, Vec<u8>>,
    data: Vec<u8>,
    /// Bytes were lost, so the next message start has to be searched for.
    lost: bool,
}

impl Half {
    fn push(&mut self, seq: u32, syn: bool, data: &[u8]) {
        if syn {
            *self = Half { next: Some(seq.wrapping_add(1)), ..Default::default() };
            return;
        }
        if data.is_empty() {
            return;
        }
        if self.next.is_none() {
            self.next = Some(seq);
            self.lost = true; // joined mid-connection
        }
        self.accept(seq, data);
        while let Some((&seq, _)) = self.early.iter().find(|(&s, _)| self.ahead(s) <= 0) {
            let d = self.early.remove(&seq).expect("just found");
            self.accept(seq, &d);
        }
        if self.early.len() > 2000 {
            // The missing piece is not coming: continue after the gap.
            let seq = *self.early.keys().min_by_key(|&&s| self.ahead(s)).expect("not empty");
            self.next = Some(seq);
            self.data.clear();
            self.lost = true;
            let d = self.early.remove(&seq).expect("just found");
            self.accept(seq, &d);
        }
    }

    fn ahead(&self, seq: u32) -> i32 {
        seq.wrapping_sub(self.next.unwrap_or(seq)) as i32
    }

    fn accept(&mut self, seq: u32, data: &[u8]) {
        let ahead = self.ahead(seq);
        if ahead > 0 {
            self.early.insert(seq, data.to_vec());
        } else if let Some(new) = data.get(ahead.unsigned_abs() as usize..).filter(|n| !n.is_empty()) {
            self.data.extend_from_slice(new);
            self.next = Some(seq.wrapping_add(data.len() as u32));
        }
    }

    fn drain(&mut self, key: &[u8], out: &mut Vec<Message>, failed: &mut u64, last_error: &mut Option<String>) {
        let mut pos = 0;
        while pos < self.data.len() {
            match sfs::frame(&self.data[pos..]) {
                Ok(Some((head, len))) => {
                    match sfs::decode(self.data[pos], &self.data[pos + head..pos + head + len], key) {
                        Ok(obj) => {
                            self.lost = false;
                            out.extend(sfs::message(obj));
                        }
                        Err(_) if self.lost => {
                            pos += 1;
                            continue;
                        }
                        Err(e) => {
                            *failed += 1;
                            *last_error = Some(e.to_string());
                        }
                    }
                    pos += head + len;
                }
                Ok(None) if self.lost && self.data.len() - pos > 1 << 20 => pos += 1,
                Ok(None) => break,
                Err(_) => {
                    self.lost = true;
                    pos += 1;
                }
            }
        }
        self.data.drain(..pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sfs::tests::packet;

    fn record(seq: u32, syn: bool, data: &[u8], from_server: bool) -> Vec<u8> {
        let (sp, dp) = if from_server { (8224u16, 40000u16) } else { (40000, 8224) };
        let mut tcp = [sp.to_be_bytes(), dp.to_be_bytes()].concat();
        tcp.extend(seq.to_be_bytes());
        tcp.extend([0, 0, 0, 0, 0x50, if syn { 2 } else { 0x10 }, 0, 0, 0, 0, 0, 0]);
        tcp.extend(data);
        let mut ip = vec![0x45, 0];
        ip.extend((20 + tcp.len() as u16).to_be_bytes());
        ip.extend([0, 0, 0, 0, 64, 6, 0, 0, 1, 2, 3, 4, 10, 0, 0, 2]);
        let f = [vec![0; 20], ip, tcp].concat();
        let n = (f.len() as u32).to_le_bytes();
        [vec![0; 8], n.to_vec(), n.to_vec(), f].concat()
    }

    fn header() -> Vec<u8> {
        let mut h = vec![0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0];
        h.extend([0; 12]);
        h.extend(276u32.to_le_bytes());
        h
    }

    fn names(m: Vec<Message>) -> Vec<String> {
        m.into_iter().map(|m| m.cmd).collect()
    }

    #[test]
    fn reorders_deduplicates_and_wraps() {
        let all = [packet("one", 1), packet("two", 2)].concat();
        let (a, rest) = all.split_at(10);
        let (b, c) = rest.split_at(20);
        let isn = u32::MAX - 4; // sequence numbers wrap inside the first segment
        let seq = |n: usize| isn.wrapping_add(1 + n as u32);
        let stream = [
            header(),
            record(isn, true, b"", true),
            record(seq(30), false, c, true),
            record(seq(0), false, a, true),
            record(seq(0), false, a, true),
            record(5, false, &packet("client", 0), false),
            record(seq(10), false, b, true),
        ]
        .concat();
        // Fed a few bytes at a time, as a pipe might deliver it.
        let mut d = Decoder::new("");
        let got: Vec<_> = stream.chunks(7).flat_map(|c| d.feed(c).unwrap()).collect();
        assert_eq!(names(got), ["one", "two"]);
        assert_eq!(d.failed, 0);
    }

    #[test]
    fn finds_the_next_message_when_joining_midway() {
        let tail = [b"\x00\x05junk".to_vec(), packet("ok", 1)].concat();
        let mut d = Decoder::new("");
        assert_eq!(names(d.feed(&[header(), record(9, false, &tail, true)].concat()).unwrap()), ["ok"]);
    }

    #[test]
    fn reports_a_capture_that_never_started() {
        assert!(Decoder::new("").feed(b"su: permission denied, sorry").is_err());
    }
}

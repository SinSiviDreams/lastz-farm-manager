//! What the app reads on a saved screenshot: `read PICTURE...`.

use farm_core::screen::Shot;

fn main() -> anyhow::Result<()> {
    for file in std::env::args().skip(1) {
        let shot = Shot::new(std::fs::read(&file)?)?;
        println!("{file}: {:?} close {:?}", shot.place(), shot.close_button());
        let mut lines: Vec<_> = shot.lines.iter().collect();
        lines.sort_by_key(|l| (l.y / 8, l.x));
        for l in lines {
            println!("  [{},{} {}x{}] {}", l.x, l.y, l.w, l.h, l.text);
        }
    }
    Ok(())
}

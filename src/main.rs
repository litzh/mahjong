use std::io::{self, BufRead, Write};
use wuhan_mahjong::Engine;
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut engine = match args.as_slice() {
        [] => Engine::play(),
        [mode] if mode == "play" => Engine::play(),
        [mode] if mode == "study" => Engine::study(),
        _ => {
            eprintln!("用法: wuhan-mahjong [play|study]");
            std::process::exit(2)
        }
    };
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().split(b'\n') {
        let response = engine.line(&line?);
        serde_json::to_writer(&mut out, &response)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}

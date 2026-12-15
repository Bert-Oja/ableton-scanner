//! Developer tool: print the metadata parsed from one or more `.als` files and
//! how long the parse took.
//!
//!   cargo run --release -p als-core --example parse -- path\to\set.als [...]

use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: parse <file.als> [...]");
        std::process::exit(2);
    }
    for path in args {
        let data = match std::fs::read(&path) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let start = Instant::now();
        let meta = als_core::parse_als(&data);
        let elapsed = start.elapsed();

        println!("{path}");
        println!("  input bytes : {}", data.len());
        println!("  parse time  : {:.2} ms", elapsed.as_secs_f64() * 1000.0);
        match meta.bpm {
            Some(bpm) => println!("  bpm         : {bpm}"),
            None => println!("  bpm         : (none)"),
        }
        println!("  tracks ({})  : {}", meta.track_names.len(), meta.track_names.join("; "));
    }
}

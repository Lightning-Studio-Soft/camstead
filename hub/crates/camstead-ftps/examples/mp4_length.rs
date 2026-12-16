//! What the ingest reads from an upload: its length and where its last
//! complete fragment ends (QA against ffprobe).
//!
//!   cargo run -p camstead-ftps --example mp4_length -- <file.mp4>…

fn main() {
    for path in std::env::args().skip(1) {
        match std::fs::read(&path) {
            Ok(bytes) => println!(
                "{path}: {} bytes, {} ms, complete to {:?}",
                bytes.len(),
                camstead_ftps::names::mp4_duration_ms(&bytes),
                camstead_ftps::names::complete_fragments_end(&bytes)
            ),
            Err(e) => println!("{path}: {e}"),
        }
    }
}

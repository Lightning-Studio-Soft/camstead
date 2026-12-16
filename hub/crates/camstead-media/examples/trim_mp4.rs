//! `cargo run -p camstead-media --example trim_mp4 -- in.mp4 out.mp4 <startMs> <endMs>`
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&a[0])?;
    let (s, e): (u64, u64) = (a[2].parse()?, a[3].parse()?);
    println!("input: {} ms", camstead_media::mp4::duration_ticks(&data) / 90);
    let out = camstead_media::mp4::trim(&data, s * 90, e * 90).ok_or("nothing selected")?;
    println!("output: {} ms, {} bytes", camstead_media::mp4::duration_ticks(&out) / 90, out.len());
    std::fs::write(&a[1], out)?;
    Ok(())
}

//! Checks cloud recording's R2 setup for real, with no hub and no plan:
//!
//!   cargo run -p camstead-recording --example r2_check -- private/cloudflare/r2-dev.json
//!
//! With the config file (`cloudflare/r2`'s JSON; never printed) it mints
//! upload credentials for one test prefix under the config's root, writes an
//! object there, checks the same credentials can't write beside it, reads
//! it back with read-only credentials, and deletes the prefix the way the
//! sweep does. It prints what happened, never a key.
use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use aws_sdk_s3::primitives::ByteStream;
use camstead_domain::recording::RecordingCredentials;
use camstead_recording::{Access, Minter, R2Config, R2Minter, RecordingBucket, S3Bucket};

fn client(cfg: &R2Config, c: &RecordingCredentials) -> aws_sdk_s3::Client {
    let conf = aws_sdk_s3::Config::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("auto"))
        .endpoint_url(cfg.endpoint())
        .force_path_style(true)
        .credentials_provider(Credentials::new(
            &c.access_key_id,
            &c.secret_access_key,
            c.session_token.clone(),
            None,
            "r2-check",
        ))
        .request_checksum_calculation(aws_sdk_s3::config::RequestChecksumCalculation::WhenRequired)
        .build();
    aws_sdk_s3::Client::from_conf(conf)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("usage: r2_check <cloudflare/r2 JSON file>")?;
    let cfg = R2Config::parse(&std::fs::read_to_string(path)?)?;
    let root = cfg.root.clone();
    let now = chrono::Utc::now();
    let prefix = format!("r1/r2-check/{}/sub/", now.timestamp());
    println!(
        "bucket {}, root {:?}, test prefix {root}{prefix}",
        cfg.bucket, root
    );

    let minter = R2Minter::new(cfg.clone())?;
    let up = minter
        .mint(Access::Upload, std::slice::from_ref(&prefix), now)
        .await?;
    println!("upload credentials: minted, expire {}", up.expires_at);
    let s3 = client(&cfg, &up);
    let key = format!("{root}{prefix}check.txt");
    s3.put_object()
        .bucket(&cfg.bucket)
        .key(&key)
        .body(ByteStream::from_static(b"camstead r2 check"))
        .send()
        .await?;
    println!("write inside the prefix: ok ({key})");
    let outside = format!("{root}r1/r2-check/{}/main/outside.txt", now.timestamp());
    match s3
        .put_object()
        .bucket(&cfg.bucket)
        .key(&outside)
        .body(ByteStream::from_static(b"x"))
        .send()
        .await
    {
        Ok(_) => println!("write OUTSIDE the prefix: ALLOWED (credentials not scoped!)"),
        Err(e) => println!(
            "write outside the prefix: refused ({})",
            e.raw_response()
                .map_or("no response".into(), |r| r.status().as_u16().to_string())
        ),
    }

    let read = minter
        .mint(Access::Read, std::slice::from_ref(&prefix), now)
        .await?;
    let got = client(&cfg, &read)
        .get_object()
        .bucket(&cfg.bucket)
        .key(&key)
        .send()
        .await?;
    let body = got.body.collect().await?.into_bytes();
    println!(
        "read back with read-only credentials: {} bytes, same: {}",
        body.len(),
        &body[..] == b"camstead r2 check"
    );

    let sweep = S3Bucket::new(
        &cfg.endpoint(),
        "auto",
        &cfg.bucket,
        &cfg.access_key_id,
        &cfg.secret_access_key,
    )
    .with_root(&root);
    let deleted = sweep.delete_prefix("r1/r2-check/").await?;
    println!("the sweep's delete under {root}r1/r2-check/: {deleted} object(s)");
    Ok(())
}

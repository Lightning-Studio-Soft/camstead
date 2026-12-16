//! How long a day's card listing takes on a real camera (2026-10-17
//! polish: "Card not reachable now"). Read only, one request at a time:
//! `Search` for a day's files (the driver's own parameter) and `GetTime`,
//! each timed, a few rounds with a pause between.
//!
//! ```text
//! CAM_USER=… CAM_PASS=… cargo run -p camstead-reolink --example sd_listing_probe -- <host> [<YYYY-MM-DD>] [rounds]
//! ```
//!
//! `CAM_USER` is the login's user (default `admin`); an empty `CAM_PASS`
//! as admin is a reset camera's factory login. Nothing is
//! written; file names and the camera's replies aren't printed.

use std::time::{Duration, Instant};

use camstead_core::api::StreamId;
use camstead_reolink::baichuan::Credentials;
use camstead_reolink::http::HttpApi;
use camstead_reolink::sd;
use serde_json::json;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> Res<()> {
    let mut args = std::env::args().skip(1);
    let host = args.next().ok_or("give the camera's address")?;
    let date = match args.next() {
        Some(d) => chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d")?,
        None => chrono::Local::now().date_naive(),
    };
    let rounds: u32 = args.next().map(|r| r.parse()).transpose()?.unwrap_or(4);
    let creds = Credentials {
        username: std::env::var("CAM_USER").unwrap_or_else(|_| "admin".into()),
        password: std::env::var("CAM_PASS").unwrap_or_default(),
    };
    let http = HttpApi::new(&host, 443, creds)?;
    let param = sd::search_param(
        date.and_hms_opt(0, 0, 0).expect("midnight"),
        date.and_hms_opt(23, 59, 59).expect("end of day"),
        false,
        StreamId::Sub,
    );
    println!("card listing of {date}, {rounds} rounds");
    for round in 1..=rounds {
        let started = Instant::now();
        let search = http.query_slow("Search", param.clone()).await;
        let search_ms = started.elapsed().as_millis();
        let files = search.as_ref().map(|v| sd::parse_files(v).len());
        let started = Instant::now();
        let time = http.query_slow("GetTime", json!({})).await;
        let time_ms = started.elapsed().as_millis();
        let clock = time.as_ref().ok().and_then(sd::parse_clock).is_some();
        println!(
            "round {round}: Search {search_ms} ms ({}), GetTime {time_ms} ms ({})",
            match &files {
                Ok(n) => format!("{n} files"),
                Err(e) => format!("failed: {e}"),
            },
            if clock {
                "ok".to_string()
            } else {
                format!("failed: {:?}", time.err())
            },
        );
        if round < rounds {
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
    http.logout().await;
    Ok(())
}

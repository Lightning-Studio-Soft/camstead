//! `HttpAnthropic` against the fake API over HTTP: headers, retries on
//! 529, count_tokens without max_tokens, and a batch's whole life.
#![cfg(feature = "fake-server")]

use std::time::Duration;

use camstead_cloud_ai::anthropic::{AiError, Anthropic, BatchOutcome, BatchRequest, HttpAnthropic};
use camstead_cloud_ai::fake::server;
use camstead_cloud_ai::prompts::{self, EventNote};

async fn client(key: &str) -> (HttpAnthropic, String) {
    let base = server::serve("fake-key").await.unwrap();
    let mut c = HttpAnthropic::new(&base, key, Duration::from_secs(5)).unwrap();
    c.backoff = Duration::from_millis(10);
    (c, base)
}

fn frame() -> Vec<u8> {
    vec![0xFF, 0xD8, 0xFF, 0xD9]
}

#[tokio::test]
async fn describes_over_http() {
    let (c, _) = client("fake-key").await;
    let body = prompts::describe_request(
        &[frame()],
        &EventNote {
            camera_name: "Porch",
            kind: "vehicle",
            local_time: "2026-12-04 15:42",
        },
    );
    let m = c.messages(&body).await.unwrap();
    assert_eq!(m.stop(), "end_turn");
    let (text, tags) = prompts::parse_description(&m.text()).unwrap();
    assert_eq!(text, "A car moves in front of the Porch camera.");
    assert_eq!(tags, vec!["vehicle"]);
    assert!(c.count_tokens(&body).await.unwrap() > 0);
}

#[tokio::test]
async fn a_bad_key_is_rejected_not_retried() {
    let (c, _) = client("wrong").await;
    let body = prompts::summary_request("2026-12-04", "Home", &[], &Default::default());
    assert_eq!(
        c.messages(&body).await.unwrap_err(),
        AiError::Rejected(401, "authentication_error".into())
    );
}

#[tokio::test]
async fn overloaded_is_retried_then_unavailable() {
    let (c, _) = client("fake-key").await;
    let body = prompts::describe_request(
        &[frame()],
        &EventNote {
            camera_name: "Overload",
            kind: "person",
            local_time: "2026-12-04 15:42",
        },
    );
    match c.messages(&body).await.unwrap_err() {
        AiError::Unavailable(m) => assert!(m.contains("529"), "{m}"),
        e => panic!("{e}"),
    }
}

#[tokio::test]
async fn a_batch_from_creation_to_results() {
    let (c, _) = client("fake-key").await;
    let reqs = vec![BatchRequest {
        custom_id: "s-hub-20261204".into(),
        params: prompts::summary_request(
            "2026-12-04",
            "Home",
            &[prompts::SummaryLine {
                local_time: "15:42".into(),
                camera_name: "Porch".into(),
                kind: "person".into(),
                description: Some("A person at the door.".into()),
            }],
            &Default::default(),
        ),
    }];
    let b = c.create_batch(&reqs).await.unwrap();
    assert!(c.batch(&b.id).await.unwrap().ended());
    let r = c.batch_results(&b.id).await.unwrap();
    assert_eq!(r[0].custom_id, "s-hub-20261204");
    let BatchOutcome::Succeeded { message } = &r[0].result else {
        panic!("{r:?}")
    };
    assert_eq!(message.text(), "A day with 1 events; nothing unusual.");
}

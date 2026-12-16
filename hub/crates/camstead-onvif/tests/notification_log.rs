//! Every ONVIF notification's topic reaches the debug log, mapped or not,
//! and a skipped one says so: the Tapo C100's soak showed no event and
//! nothing said whether the camera sent any (2026-12-05). Alone in its test
//! binary: tracing caches each log line's interest globally, and a test that
//! parsed first with no subscriber would turn them off.

#[test]
fn every_notification_topic_is_logged_at_debug() {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let buf = Buf::default();
    let sink = buf.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || sink.clone())
        .finish();
    let xml = r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:wsnt="http://docs.oasis-open.org/wsn/b-2" xmlns:tt="http://www.onvif.org/ver10/schema"><s:Body><PullMessagesResponse>
<wsnt:NotificationMessage><wsnt:Topic>tns1:RuleEngine/CellMotionDetector/Motion</wsnt:Topic><wsnt:Message><tt:Message PropertyOperation="Changed"><tt:Source><tt:SimpleItem Name="VideoSourceConfigurationToken" Value="vsconf"/></tt:Source><tt:Data><tt:SimpleItem Name="IsMotion" Value="true"/></tt:Data></tt:Message></wsnt:Message></wsnt:NotificationMessage>
<wsnt:NotificationMessage><wsnt:Topic>tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent</wsnt:Topic><wsnt:Message><tt:Message PropertyOperation="Changed"><tt:Data><tt:SimpleItem Name="IsBabyCry" Value="true"/></tt:Data></tt:Message></wsnt:Message></wsnt:NotificationMessage>
<wsnt:NotificationMessage><wsnt:Topic>tns1:Device/Trigger/Odd</wsnt:Topic><wsnt:Message><tt:Message/></wsnt:Message></wsnt:NotificationMessage>
</PullMessagesResponse></s:Body></s:Envelope>"#;
    let messages = tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        camstead_onvif::events::parse_notifications(xml).unwrap()
    });
    assert_eq!(messages.len(), 2);
    let log = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("DEBUG"), "{log}");
    assert!(
        log.contains("topic=tns1:RuleEngine/CellMotionDetector/Motion") && log.contains("IsMotion"),
        "{log}"
    );
    assert!(log.contains("readings=[(Motion, On)]"), "{log}");
    assert!(log.contains("topic=tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent"), "{log}");
    assert!(log.contains("tns1:Device/Trigger/Odd") && log.contains("skipped"), "{log}");
}

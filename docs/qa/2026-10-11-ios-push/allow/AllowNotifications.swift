import XCTest

/// System UI a Flutter integration test can't reach, for push_ios_qa.sh on
/// the Simulator:
///  - testAllow taps "Allow" on iOS's notification prompt (once per install);
///  - testOpenAlert waits for Camstead's "Person / Test camera" alert, as
///    the notification extension writes it, and taps it.
final class AllowNotifications: XCTestCase {
  let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

  func testAllow() {
    let allow = springboard.buttons["Allow"]
    if allow.waitForExistence(timeout: 300) {
      allow.tap()
      print("ALLOW_TAPPED")
    } else {
      print("NO_PROMPT")
    }
  }

  /// testOpenAlert, but first a long press opens the alert so its picture
  /// shows (ADR 0019); the host captures the frame after ALERT_EXPANDED.
  func testExpandThenOpen() {
    let match = NSPredicate(format: "label CONTAINS 'Person' AND label CONTAINS 'Test camera'")
    let alert = springboard.descendants(matching: .any).matching(match).firstMatch
    XCTAssertTrue(alert.waitForExistence(timeout: 60), "no alert written by the extension")
    print("ALERT_SEEN \(alert.label)")
    alert.press(forDuration: 1.5)
    print("ALERT_EXPANDED")
    sleep(8)
    let open = springboard.descendants(matching: .any).matching(match).firstMatch
    if open.waitForExistence(timeout: 5) { open.tap() }
    print("ALERT_TAPPED")
  }

  func testOpenAlert() {
    let alert = springboard.descendants(matching: .any).matching(
      NSPredicate(format: "label CONTAINS 'Person' AND label CONTAINS 'Test camera'")
    ).firstMatch
    XCTAssertTrue(alert.waitForExistence(timeout: 60), "no alert written by the extension")
    print("ALERT_SEEN \(alert.label)")
    alert.tap()
    print("ALERT_TAPPED")
  }
}

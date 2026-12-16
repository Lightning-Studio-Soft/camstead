import XCTest

/// System prompts a Flutter integration test can't reach, on a real
/// iPhone (2026-10-17 QA). Runs next to a journey: for LOOP_SECONDS it
/// watches SpringBoard and taps "Allow" on the Local Network and
/// notification prompts (they come back on every fresh install). Other
/// alerts are only printed, never tapped.
final class AllowPrompts: XCTestCase {
  let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

  func testAllowPrompts() {
    let seconds = Double(ProcessInfo.processInfo.environment["LOOP_SECONDS"] ?? "") ?? 900
    let end = Date().addingTimeInterval(seconds)
    print("ALLOW_WATCHING \(Int(seconds)) s")
    while Date() < end {
      let alert = springboard.alerts.firstMatch
      if alert.waitForExistence(timeout: 2) {
        let label = alert.label
        let text = (label + " " + alert.staticTexts.allElementsBoundByIndex.map { $0.label }.joined(separator: " "))
        let lower = text.lowercased()
        if lower.contains("local network") || lower.contains("send you notifications") {
          let allow = alert.buttons["Allow"]
          if allow.exists {
            allow.tap()
            print("ALLOW_TAPPED \(label)")
            sleep(1)
            continue
          }
        }
        print("ALERT_SEEN \(label)")
        sleep(3)
      }
    }
    print("ALLOW_DONE")
  }
}

import XCTest

/// System UI a Flutter test can't reach, for the alerts QA on the Simulator
/// (docs/qa/2026-12-13-alerts). The host passes what to do in environment
/// variables (`TEST_RUNNER_<NAME>=…` on xcodebuild) and reads the markers
/// each test prints (ALLOW_TAPPED, ALERT_SEEN, ACTIONS_SHOWN, ACTION_TAPPED,
/// SEEN, TAPPED, APP_STATE).
///  - testAllow: "Allow" on iOS's notification prompt.
///  - testAlert: the alert whose label has ALERT, long-pressed when PRESS is
///    set (then the button named PRESS is tapped; "-" only shows them), or
///    tapped. SHOT=<path prefix> saves the frames.
///  - testSeen: waits (WAIT s) for a notification with TEXT, saves SHOT; with
///    TAP=1 taps it.
///  - testTapSystem: BUTTON in an iOS dialog.
///  - testTapApp: taps the app's element with LABEL.
///  - testOpenSettings: iOS Settings → Camstead → Notifications → the app's link.
final class AlertsUI: XCTestCase {
  let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
  let camstead = XCUIApplication(bundleIdentifier: "com.mycamstead.app")
  let env = ProcessInfo.processInfo.environment

  func has(_ text: String) -> NSPredicate { NSPredicate(format: "label CONTAINS %@", text) }

  func shot(_ name: String) {
    guard let prefix = env["SHOT"] else { return }
    let png = XCUIScreen.main.screenshot().pngRepresentation
    try? png.write(to: URL(fileURLWithPath: "\(prefix)_\(name).png"))
  }

  func state() -> String {
    switch camstead.state {
    case .runningForeground: return "foreground"
    case .runningBackground, .runningBackgroundSuspended: return "background"
    case .notRunning: return "not running"
    default: return "unknown"
    }
  }

  func testAllow() {
    let allow = springboard.buttons["Allow"]
    if allow.waitForExistence(timeout: 300) {
      allow.tap()
      print("ALLOW_TAPPED")
    } else {
      print("NO_PROMPT")
    }
  }

  /// A button of iOS's own dialogs ("Open" under "Open in Camstead?", ...).
  func testTapSystem() {
    let name = env["BUTTON"] ?? "Open"
    let button = springboard.buttons[name]
    XCTAssertTrue(button.waitForExistence(timeout: 30), "no \(name) button")
    button.tap()
    print("TAPPED \(name)")
  }

  func testAlert() {
    let text = env["ALERT"] ?? "saw"
    // Only a fresh one ("now"): older alerts stay in Notification Center.
    if env["CENTER"] == "1" {
      // An alert already in Notification Center (the hub may be gone by now).
      springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.0)).press(
        forDuration: 0.1, thenDragTo: springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.8)))
      sleep(1)
    }
    let fresh = env["FRESH"] == "0"
      ? NSPredicate(format: "label CONTAINS %@", text)
      : NSPredicate(format: "label CONTAINS %@ AND label CONTAINS ', now,'", text)
    var alert = springboard.descendants(matching: .any).matching(fresh).firstMatch
    XCTAssertTrue(alert.waitForExistence(timeout: Double(env["WAIT"] ?? "90") ?? 90), "no alert with \(text)")
    print("ALERT_SEEN \(alert.label)")
    if env["EXPAND"] == "1" {
      // A stack in Notification Center opens on a tap; its top alert takes the long press.
      alert.tap()
      sleep(1)
      alert = springboard.descendants(matching: .any).matching(fresh).firstMatch
    }
    print("APP_STATE_BEFORE \(state())")
    shot("alert")
    guard let press = env["PRESS"], !press.isEmpty else {
      alert.tap()
      print("ALERT_TAPPED")
      return
    }
    alert.press(forDuration: 1.5)
    let button = springboard.buttons[press]
    if press == "-" {
      sleep(2)
    } else {
      XCTAssertTrue(button.waitForExistence(timeout: 10), "no button \(press)")
    }
    let labels = springboard.buttons.allElementsBoundByIndex.map { $0.label }.filter { !$0.isEmpty }
    print("ACTIONS_SHOWN \(labels.joined(separator: " | "))")
    shot("actions")
    if press != "-" {
      button.tap()
      print("ACTION_TAPPED \(press)")
      sleep(1)
      print("APP_STATE_AFTER \(state())")
      shot("after")
      if press.hasPrefix("Snooze") {
        // A good answer is quiet (in the list only), a bad one a banner: look in
        // Notification Center until it says "Snoozed until ..." or "Couldn't snooze".
        print("TAP_EPOCH \(Int(Date().timeIntervalSince1970))")
        let started = Date()
        let limit = Double(env["SAYS"] ?? "45") ?? 45
        var said: String?
        while said == nil, Date().timeIntervalSince(started) < limit {
          sleep(3)
          springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.0)).press(
            forDuration: 0.1, thenDragTo: springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.8)))
          let hit = springboard.descendants(matching: .any).matching(
            NSPredicate(format: "(label CONTAINS 'Snoozed' OR label CONTAINS 'Couldn') AND label CONTAINS ', now,'")
          ).firstMatch
          if hit.waitForExistence(timeout: 2) {
            said = hit.label
            shot("said")
            if env["TAPSAID"] == "1" {
              hit.tap()
              print("TAPPED_SAID")
            }
          } else {
            springboard.swipeUp()
          }
        }
        print("SNOOZE_SAID \(said ?? "nothing") after \(Int(Date().timeIntervalSince(started))) s")
      }
    }
  }

  func testSeen() {
    let text = env["TEXT"] ?? "Snoozed"
    let started = Date()
    let found = springboard.descendants(matching: .any).matching(has(text)).firstMatch
    XCTAssertTrue(found.waitForExistence(timeout: Double(env["WAIT"] ?? "40") ?? 40), "no notification with \(text)")
    print("SEEN \(found.label) after \(Int(Date().timeIntervalSince(started))) s")
    print("APP_STATE_AFTER \(state())")
    shot("seen")
    if env["TAP"] == "1" {
      found.tap()
      print("TAPPED \(text)")
    }
  }

  func testTapApp() {
    let label = env["LABEL"] ?? ""
    // An exact button first ("Pair"), then any element that has the text.
    var element = camstead.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
    if !element.waitForExistence(timeout: 5) {
      element = camstead.descendants(matching: .any).matching(has(label)).firstMatch
    }
    XCTAssertTrue(element.waitForExistence(timeout: 30), "no \(label) in the app")
    element.tap()
    print("TAPPED \(label)")
  }

  /// A tap at X, Y (fractions of the screen), where nothing names the target.
  func testTapAt() {
    let x = Double(env["X"] ?? "0.5") ?? 0.5
    let y = Double(env["Y"] ?? "0.5") ?? 0.5
    camstead.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)).tap()
    print("TAPPED at \(x), \(y)")
  }

  /// Pulls Notification Center down, saves SHOT and prints what Camstead put there.
  func testCenter() {
    let from = springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.0))
    from.press(forDuration: 0.1, thenDragTo: springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.8)))
    sleep(2)
    shot("center")
    let ours = springboard.descendants(matching: .any).matching(has("Camstead")).allElementsBoundByIndex
    for e in ours.prefix(12) { print("CENTER \(e.label)") }
    let said = springboard.descendants(matching: .any).matching(has("Snooze")).allElementsBoundByIndex
    for e in said.prefix(6) { print("CENTER \(e.label)") }
  }

  /// iOS Settings → search "Camstead" → its page → Notifications → the app's own link.
  func testOpenSettings() {
    let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
    settings.terminate()
    settings.launch()
    func labels() -> String {
      settings.descendants(matching: .any).allElementsBoundByIndex
        .map { $0.label }.filter { !$0.isEmpty }.prefix(40).joined(separator: " | ")
    }
    // The Simulator's search has no index; Apps lists every app.
    let apps = settings.staticTexts["Apps"]
    for _ in 0..<12 where !apps.isHittable { settings.swipeUp() }
    XCTAssertTrue(apps.isHittable, "no Apps row")
    apps.tap()
    sleep(2)
    shot("s1_apps")
    print("SETTINGS_APPS \(labels())")
    let hit = settings.staticTexts["Camstead"]
    for _ in 0..<8 where !hit.isHittable { settings.swipeUp() }
    XCTAssertTrue(hit.isHittable, "no Camstead row")
    hit.tap()
    sleep(2)
    shot("s2_app")
    print("SETTINGS_APP \(labels())")
    let notifications = settings.staticTexts["Notifications"]
    XCTAssertTrue(notifications.waitForExistence(timeout: 10), "no Notifications row")
    notifications.tap()
    sleep(2)
    shot("s3_notifications")
    print("SETTINGS_NOTIFICATIONS \(labels())")
    let link = settings.descendants(matching: .any).matching(has("Camstead Notification Settings")).firstMatch
    XCTAssertTrue(link.waitForExistence(timeout: 10), "no app settings link")
    print("LINK_LABEL \(link.label)")
    link.tap()
    sleep(4)
    print("APP_STATE_AFTER \(state())")
    shot("s4_after")
  }
}

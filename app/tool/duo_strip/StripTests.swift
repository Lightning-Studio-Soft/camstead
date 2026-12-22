// Presses iOS's own buttons beside an iPhone Duo's camera, in the app's demo
// mode, and takes the pictures. Run by run.sh.
import UIKit
import XCTest

final class StripTests: XCTestCase {
  private let app = XCUIApplication(bundleIdentifier: "com.mycamstead.app")
  private var out: String { ProcessInfo.processInfo.environment["OUT"] ?? NSTemporaryDirectory() }
  private var label: String { ProcessInfo.processInfo.environment["LABEL"] ?? "light" }

  override func setUp() {
    continueAfterFailure = true
    // Only the test of the names needs no app.
    if name.contains("Symbol") { return }
    let side = name.contains("Side")
    XCUIDevice.shared.orientation = side ? .landscapeLeft : .portrait
    // main.dart beside this file reads it and asks iOS to turn.
    try? Data((side ? "left" : "").utf8).write(to: URL(fileURLWithPath: "\(out)/turn"))
    if let edge = ProcessInfo.processInfo.environment["CASE_EDGE"] {
      app.launchEnvironment = ["CASE_EDGE": edge]
    }
    app.launch()
    let demo = app.buttons.matching(
      NSPredicate(format: "label CONTAINS[c] 'demo' AND NOT label CONTAINS[c] 'set up'")
    ).firstMatch
    if demo.waitForExistence(timeout: 30) {
      sleep(2)
      shot("\(posture)-welcome")
      // Below the fold on its side.
      for _ in 0..<4 where !demo.isHittable { app.swipeUp() }
      demo.tap()
    }
    XCTAssertTrue(button("Add camera").waitForExistence(timeout: 30), app.debugDescription)
    sleep(3)
  }

  private var posture: String { name.contains("Side") ? "side" : "closed" }

  /// iOS's own, or one of the app's, whose tooltip is said after its name.
  private func button(_ name: String) -> XCUIElement {
    app.buttons.matching(NSPredicate(format: "label == %@ OR label BEGINSWITH %@", name, name + "\n"))
      .firstMatch
  }

  private func shot(_ name: String) {
    sleep(1)
    let picture = XCUIScreen.main.screenshot().image
    // As it is held: the pixels are the display's own way up.
    let upright = UIGraphicsImageRenderer(size: picture.size, format: picture.imageRendererFormat)
      .pngData { _ in picture.draw(at: .zero) }
    let window = app.windows.firstMatch.frame.size
    print("STRIP \(name) picture \(picture.size) way \(picture.imageOrientation.rawValue) app \(window)")
    try? upright.write(to: URL(fileURLWithPath: "\(out)/\(label)-\(name).png"))
  }

  /// The strip may show only the picked tab: a tap on it opens the others.
  private func pickTab(_ name: String, from now: String) {
    if !button(name).isHittable { button(now).tap() }
    XCTAssertTrue(button(name).waitForExistence(timeout: 5), name)
    button(name).tap()
    sleep(2)
  }

  private func labelled(_ format: String) -> XCUIElement {
    app.descendants(matching: .any).matching(NSPredicate(format: format)).firstMatch
  }

  private func reach(_ element: XCUIElement) {
    for _ in 0..<6 where !element.isHittable {
      app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.8)).press(
        forDuration: 0.05,
        thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.45)))
      sleep(1)
    }
  }

  private func live() {
    shot("\(posture)-cameras")
    let camera = labelled("label BEGINSWITH 'Front Door'")
    XCTAssertTrue(camera.waitForExistence(timeout: 10))
    reach(camera)
    camera.tap()
    XCTAssertTrue(button("Camera settings").waitForExistence(timeout: 10))
    sleep(4)
    shot("\(posture)-live")
    button("Alerts").tap()
    XCTAssertTrue(labelled("label CONTAINS 'Front Door alerts'").waitForExistence(timeout: 5))
    sleep(1)
    shot("\(posture)-alerts")
    button("Back").tap()
    XCTAssertTrue(button("Camera settings").waitForExistence(timeout: 5))
    sleep(2)
    button("Full screen").tap()
    sleep(3)
    shot("\(posture)-full")
    button("Exit full screen").tap()
    sleep(3)
    shot("\(posture)-live-after")
    XCTAssertTrue(button("Back").waitForExistence(timeout: 5))
    button("Back").tap()
    XCTAssertTrue(button("Add camera").waitForExistence(timeout: 5))
  }

  private func clip() {
    pickTab("History", from: "Cameras")
    shot("\(posture)-history")
    let clip = labelled("label CONTAINS[c] 'rang front door' OR label CONTAINS[c] 'a person'")
    // Below the fold on its side: there once the list has moved.
    reach(clip)
    XCTAssertTrue(clip.waitForExistence(timeout: 10), app.debugDescription)
    clip.tap()
    XCTAssertTrue(button("Full screen").waitForExistence(timeout: 15), app.debugDescription)
    sleep(2)
    shot("\(posture)-clip")
    let trim = button("Trim")
    reach(trim)
    sleep(2)
    trim.tap()
    sleep(2)
    shot("\(posture)-sheet")
    // A tap above the sheet closes it.
    app.coordinate(withNormalizedOffset: CGVector(dx: 0.42, dy: 0.05)).tap()
    sleep(2)
    for _ in 0..<3 where !button("Full screen").isHittable { app.swipeDown() }
    button("Full screen").tap()
    sleep(2)
    if !button("Exit full screen").exists {
      app.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.4)).tap()
    }
    shot("\(posture)-clip-full")
    button("Exit full screen").tap()
    sleep(3)
    button("Back").tap()
    sleep(2)
  }

  private func settings() {
    pickTab("Settings", from: "Cameras")
    shot("\(posture)-settings")
    labelled("label BEGINSWITH 'Appearance'").tap()
    XCTAssertTrue(button("Back").waitForExistence(timeout: 5))
    sleep(1)
    shot("\(posture)-appearance")
    button("Back").tap()
    XCTAssertTrue(button("Settings").waitForExistence(timeout: 5))
  }

  func test1Live() { live() }
  func test2LiveOnSide() { live() }
  func test3Clip() { clip() }
  func test4ClipOnSide() { clip() }
  func test5Settings() { settings() }
  func test6SettingsOnSide() { settings() }

  /// iOS draws nothing for a name it doesn't have.
  func testEverySymbolExists() {
    for name in symbolNames { XCTAssertNotNil(UIImage(systemName: name), name) }
  }
}

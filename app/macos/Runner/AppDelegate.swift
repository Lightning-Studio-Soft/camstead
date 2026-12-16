import Cocoa
import FlutterMacOS
import IOKit.pwr_mgt
import ServiceManagement

@main
class AppDelegate: FlutterAppDelegate {
  // ADR 0109, the desktop hub: while this Mac is the hub, closing the
  // window keeps the app (and the hub inside it) running in the menu bar.
  override func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    return !DesktopHub.shared.keepRunning
  }

  override func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool {
    return true
  }

  // The window isn't visible at launch (MainMenu.xib): it shows now,
  // unless macOS opened the app at login while it's the hub.
  override func applicationDidFinishLaunching(_ notification: Notification) {
    DesktopHub.shared.launchedAtLogin = DesktopHub.launchedAsLoginItem()
    if DesktopHub.shared.launchedAtLogin {
      NSApp.setActivationPolicy(.accessory)
    } else {
      mainFlutterWindow?.makeKeyAndOrderFront(nil)
    }
    // FlutterAppDelegate's own, when it has one (its header doesn't say).
    if Self.flutterHas(#selector(NSApplicationDelegate.applicationDidFinishLaunching(_:))) {
      super.applicationDidFinishLaunching(notification)
    }
  }

  // Opened again (Finder, Spotlight, the Dock) while it runs hidden.
  override func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
    if !flag { DesktopHub.shared.showWindow() }
    return true
  }

  // Quit while it's the hub (⌘Q, the menu bar item, a logout): the hub
  // inside stops cleanly first (Dart's Quit), then the app goes.
  override func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let hub = DesktopHub.shared
    if !hub.keepRunning || hub.quitting {
      if Self.flutterHas(#selector(NSApplicationDelegate.applicationShouldTerminate(_:))) {
        return super.applicationShouldTerminate(sender)
      }
      return .terminateNow
    }
    hub.quitLater()
    return .terminateLater
  }

  private static func flutterHas(_ selector: Selector) -> Bool {
    FlutterAppDelegate.instancesRespond(to: selector)
  }
}

/// The desktop hub's side of the runner (ADR 0109), on the
/// `camstead/desktop_hub` channel (`lib/core/desktop/desktop_shell.dart`):
/// the menu-bar item (Open, Pair a phone, Quit), the login item
/// (SMAppService, macOS 13), the window that hides instead of closing,
/// keeping the Mac awake (an IOKit assertion).
final class DesktopHub: NSObject {
  static let shared = DesktopHub()

  private var channel: FlutterMethodChannel?
  private weak var window: NSWindow?
  private var statusItem: NSStatusItem?
  private var awake: IOPMAssertionID = 0
  private var awakeHeld = false
  private var pendingQuit = false

  /// Closing the window hides it (the hub of the home).
  var keepRunning = false
  /// Dart stopped the hub: the next terminate goes through.
  var quitting = false
  /// macOS opened the app at login (no window until it's opened).
  var launchedAtLogin = false

  /// The Apple Event macOS sends a login item at launch.
  static func launchedAsLoginItem() -> Bool {
    guard let event = NSAppleEventManager.shared().currentAppleEvent else { return false }
    return event.eventID == kAEOpenApplication
      && event.paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
  }

  func attach(messenger: FlutterBinaryMessenger, window: NSWindow) {
    self.window = window
    let channel = FlutterMethodChannel(name: "camstead/desktop_hub", binaryMessenger: messenger)
    channel.setMethodCallHandler { [weak self] call, result in
      self?.handle(call, result: result) ?? result(FlutterMethodNotImplemented)
    }
    self.channel = channel
  }

  private func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    switch call.method {
    case "setTray":
      result(setTray(call.arguments as? [String: String]))
    case "setOpenAtLogin":
      result(setOpenAtLogin(call.arguments as? Bool ?? false))
    case "openAtLogin":
      result(openAtLogin())
    case "setKeepRunning":
      keepRunning = call.arguments as? Bool ?? false
      result(nil)
    case "setKeepAwake":
      result(setKeepAwake(call.arguments as? Bool ?? false))
    case "launchedHidden":
      result(launchedAtLogin)
    case "showWindow":
      showWindow()
      result(nil)
    case "closeWindow":
      // The menu bar's Close (⌘W): as the close button, so it hides while
      // this Mac is the hub (MainFlutterWindow.close).
      window?.performClose(nil)
      result(nil)
    case "quit":
      result(nil)
      quit()
    case "openLoginItems":
      if #available(macOS 13.0, *) { SMAppService.openSystemSettingsLoginItems() }
      result(nil)
    case "allowIncoming":
      // macOS asks on its own the first time the hub listens (if its
      // firewall is on).
      result(true)
    default:
      result(FlutterMethodNotImplemented)
    }
  }

  // MARK: The menu-bar item

  private func setTray(_ labels: [String: String]?) -> Bool {
    guard let labels else {
      if let item = statusItem { NSStatusBar.system.removeStatusItem(item) }
      statusItem = nil
      return false
    }
    let item = statusItem ?? NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    if let button = item.button {
      let image = NSImage(systemSymbolName: "video.fill", accessibilityDescription: labels["tooltip"])
      image?.isTemplate = true
      button.image = image
      button.toolTip = labels["tooltip"]
    }
    let menu = NSMenu()
    menu.addItem(entry(labels["open"] ?? "Open", #selector(trayOpen)))
    menu.addItem(entry(labels["pair"] ?? "Pair a phone", #selector(trayPair)))
    menu.addItem(.separator())
    menu.addItem(entry(labels["quit"] ?? "Quit", #selector(trayQuit)))
    item.menu = menu
    statusItem = item
    return true
  }

  private func entry(_ title: String, _ action: Selector) -> NSMenuItem {
    let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
    item.target = self
    return item
  }

  @objc private func trayOpen() { tray("open") }
  @objc private func trayPair() { tray("pair") }
  @objc private func trayQuit() { tray("quit") }

  private func tray(_ action: String) {
    channel?.invokeMethod("tray", arguments: action)
  }

  // MARK: The window

  func showWindow() {
    NSApp.setActivationPolicy(.regular)
    window?.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)
  }

  /// The window's close button while it's the hub: out of sight, and out
  /// of the Dock and the app switcher.
  func hideWindow() {
    window?.orderOut(nil)
    NSApp.setActivationPolicy(.accessory)
  }

  /// A terminate is waiting for Dart to stop the hub; a few seconds at
  /// most.
  func quitLater() {
    pendingQuit = true
    tray("quit")
    DispatchQueue.main.asyncAfter(deadline: .now() + 6) { [weak self] in
      guard let self, self.pendingQuit else { return }
      self.pendingQuit = false
      NSApp.reply(toApplicationShouldTerminate: true)
    }
  }

  private func quit() {
    quitting = true
    if pendingQuit {
      pendingQuit = false
      NSApp.reply(toApplicationShouldTerminate: true)
    } else {
      NSApp.terminate(nil)
    }
  }

  // MARK: Open at login (macOS 13: SMAppService)

  // `.notFound` is also what an app never registered reads (seen on macOS
  // 26 for a build outside /Applications): it counts as off, so a start
  // tries to register it, and a register that fails says why.
  private func openAtLogin() -> String {
    guard #available(macOS 13.0, *) else { return "unavailable" }
    switch SMAppService.mainApp.status {
    case .enabled: return "on"
    case .requiresApproval: return "approval"
    case .notRegistered, .notFound: return "off"
    @unknown default: return "unavailable"
    }
  }

  private func setOpenAtLogin(_ on: Bool) -> String {
    guard #available(macOS 13.0, *) else { return "unavailable" }
    do {
      if on {
        if SMAppService.mainApp.status != .enabled { try SMAppService.mainApp.register() }
      } else if SMAppService.mainApp.status == .enabled
        || SMAppService.mainApp.status == .requiresApproval
      {
        try SMAppService.mainApp.unregister()
      }
    } catch {
      NSLog("camstead desktop-hub: login item: \(error.localizedDescription)")
      return "error:\(error.localizedDescription)"
    }
    return openAtLogin()
  }

  // MARK: Keep awake (the display may sleep, the Mac doesn't)

  private func setKeepAwake(_ on: Bool) -> Bool {
    if on {
      if awakeHeld { return true }
      let made = IOPMAssertionCreateWithName(
        kIOPMAssertionTypePreventUserIdleSystemSleep as CFString,
        IOPMAssertionLevel(kIOPMAssertionLevelOn),
        "Camstead: this Mac is the hub" as CFString,
        &awake)
      awakeHeld = made == kIOReturnSuccess
      return awakeHeld
    }
    if awakeHeld { IOPMAssertionRelease(awake) }
    awakeHeld = false
    return false
  }
}

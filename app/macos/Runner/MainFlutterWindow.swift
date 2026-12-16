import Cocoa
import FlutterMacOS

class MainFlutterWindow: NSWindow {
  override func awakeFromNib() {
    let flutterViewController = FlutterViewController()
    self.contentViewController = flutterViewController

    // ADR 0109: 1280 by 800 the first time, centred, at least 400 by 600;
    // then the size and place it was left at (the window's own autosave,
    // set before it shows, so it never jumps).
    self.title = "Camstead"
    self.contentMinSize = NSSize(width: 400, height: 600)
    self.setContentSize(NSSize(width: 1280, height: 800))
    self.center()
    self.setFrameAutosaveName("CamsteadMainWindow")

    RegisterGeneratedPlugins(registry: flutterViewController)
    // The desktop hub's menu-bar item, login item and window (AppDelegate.swift).
    DesktopHub.shared.attach(messenger: flutterViewController.engine.binaryMessenger, window: self)

    super.awakeFromNib()
  }

  // While this Mac is the hub, the close button (and ⌘W) hides the window:
  // the app and the hub inside it keep running in the menu bar.
  override func close() {
    if DesktopHub.shared.keepRunning && !DesktopHub.shared.quitting {
      DesktopHub.shared.hideWindow()
      return
    }
    super.close()
  }
}

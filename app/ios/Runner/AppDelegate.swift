import Flutter
import UIKit
import UserNotifications
import native_geofence

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    // Geofence events can start the app in the background: its headless
    // engine needs the same plugins (secure storage, prefs, networking).
    NativeGeofencePlugin.setPluginRegistrantCallback { registry in
      GeneratedPluginRegistrant.register(with: registry)
    }
    // An alert's buttons can start the app in the background, before any
    // plugin: the delegate must be here. It passes the rest on to the
    // plugins (Firebase's taps, flutter_local_notifications).
    UNUserNotificationCenter.current().delegate = self
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  override func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    if response.actionIdentifier == AlertActions.snooze {
      AlertActions.snooze(response.notification, done: completionHandler)
      return
    }
    AlertActions.launched(by: response)
    if response.actionIdentifier == AlertActions.settings {
      // Not through Firebase: with the app closed its "message opened" event comes
      // before Dart listens and is lost. Dart asks for this one when it starts.
      AlertActions.openSettings(response.notification.request.content.userInfo)
      completionHandler()
    } else if AlertActions.opened(response) {
      completionHandler()
    } else {
      super.userNotificationCenter(
        center, didReceive: response, withCompletionHandler: completionHandler)
    }
  }

  override func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler:
      @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    if AlertActions.isOurs(notification) {
      completionHandler([.banner, .list])
    } else {
      super.userNotificationCenter(
        center, willPresent: notification, withCompletionHandler: completionHandler)
    }
  }

  /// iOS Settings' "Camstead Notification Settings": the app's own
  /// alerts page.
  override func userNotificationCenter(
    _ center: UNUserNotificationCenter, openSettingsFor notification: UNNotification?
  ) {
    AlertActions.openSettings(notification?.request.content.userInfo ?? [:])
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    // The buttons beside an iPhone Duo's camera (ADR 0122).
    SideStripChannel.register(with: engineBridge.applicationRegistrar.messenger())
    // Matter pairing through Apple's sheet (ADR 0102).
    if let registrar = engineBridge.pluginRegistry.registrar(forPlugin: "MatterPairingPlugin") {
      MatterPairingPlugin.register(with: registrar)
    }
    // An alert's buttons, and iOS Settings' way in to the alerts.
    if let registrar = engineBridge.pluginRegistry.registrar(forPlugin: "AlertActions") {
      AlertActions.register(with: registrar)
    }
    // The ring's own sound, from a picked file (ADR 0119).
    if let registrar = engineBridge.pluginRegistry.registrar(forPlugin: "RingSoundPlugin") {
      RingSoundPlugin.register(with: registrar)
    }
  }
}

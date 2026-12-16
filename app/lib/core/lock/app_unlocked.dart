/// Completes once the app isn't locked (App lock, ADR 0009). An alert can
/// open the app straight into a screen; what that screen does with the
/// microphone waits for this, so nothing listens behind the lock screen.
abstract interface class AppUnlocked {
  Future<void> wait();
}

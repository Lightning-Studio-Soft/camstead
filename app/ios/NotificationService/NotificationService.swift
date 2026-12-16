import UserNotifications

/// Camstead's pushes reach iOS as a generic "Camstead" alert with an
/// encrypted payload (contracts/push.md). This extension decrypts it on the
/// phone and shows what the camera saw ("Garden saw someone"), with the
/// event's picture when the hub left one at its helper. Anything it can't
/// read keeps the generic alert.
final class NotificationService: UNNotificationServiceExtension {
  private var contentHandler: ((UNNotificationContent) -> Void)?
  private var content: UNMutableNotificationContent?
  private var task: URLSessionDataTask?

  override func didReceive(
    _ request: UNNotificationRequest,
    withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
  ) {
    guard let content = request.content.mutableCopy() as? UNMutableNotificationContent else {
      contentHandler(request.content)
      return
    }
    self.contentHandler = contentHandler
    self.content = content
    let info = request.content.userInfo
    guard info["v"] as? String == "1", let ciphertext = info["ciphertext"] as? String,
      let group = Bundle.main.object(forInfoDictionaryKey: "CamsteadPushGroup") as? String,
      let share = PushShare.read(group: group),
      let alert = PushAlert.open(
        ciphertext: ciphertext, seed: share.seed, hubIds: share.hubIds, now: Date()),
      let title = share.title(for: alert)
    else {
      deliver()
      return
    }
    content.title = title
    content.body = share.body(for: alert)
    content.threadIdentifier = "\(alert.hubId):\(alert.cameraId)"
    if let ring = alert.ring {
      // A doorbell ring (ADR 0023): Answer and Dismiss (the app registers
      // the category), and through Focus as time-sensitive, except in the
      // phone's quiet hours. Time-sensitive needs the app's entitlement;
      // without it iOS shows it as an ordinary alert.
      content.categoryIdentifier = PushRing.category
      if ring.quiet {
        content.interruptionLevel = .passive
        content.sound = nil
      } else {
        content.interruptionLevel = .timeSensitive
        // The sound this phone picked (ADR 0119); iOS plays its default
        // if the file has gone.
        content.sound =
          share.ringSound.map { UNNotificationSound(named: UNNotificationSoundName($0)) }
          ?? .default
      }
    } else {
      content.categoryIdentifier = share.category(for: alert)
    }
    guard let picture = alert.picture, !share.hidePictures,
      let url = share.helpers[alert.hubId].flatMap(picture.url(at:))
    else {
      deliver()
      return
    }
    let waits = alert.ring == nil ? PushPicture.waits : PushPicture.ringWaits
    fetch(picture, from: url, tries: waits[...])
  }

  /// Tries again while the hub hasn't left it (404), then shows the alert
  /// with it or without.
  private func fetch(_ picture: PushPicture, from url: URL, tries: ArraySlice<TimeInterval>) {
    guard let wait = tries.first else {
      deliver()
      return
    }
    // The alert's state lives on the main queue (the time limit fires there).
    DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
      guard let self, self.contentHandler != nil else { return }
      var request = URLRequest(url: url)
      request.timeoutInterval = 5
      let task = URLSession.shared.dataTask(with: request) { [weak self] data, response, _ in
        let status = (response as? HTTPURLResponse)?.statusCode
        let jpeg = status == 200 ? data.flatMap(picture.open(answer:)) : nil
        DispatchQueue.main.async {
          guard let self, self.contentHandler != nil else { return }
          if let jpeg {
            self.attach(jpeg)
            self.deliver()
          } else if status == nil || status == 404 {
            self.fetch(picture, from: url, tries: tries.dropFirst())
          } else {
            self.deliver()
          }
        }
      }
      self.task = task
      task.resume()
    }
  }

  private func attach(_ jpeg: Data) {
    let file = FileManager.default.temporaryDirectory
      .appendingPathComponent(UUID().uuidString).appendingPathExtension("jpg")
    guard (try? jpeg.write(to: file)) != nil,
      let attachment = try? UNNotificationAttachment(
        identifier: "picture", url: file,
        options: [UNNotificationAttachmentOptionsTypeHintKey: "public.jpeg"])
    else { return }
    content?.attachments = [attachment]
  }

  /// Once: with what's ready.
  private func deliver() {
    guard let contentHandler, let content else { return }
    self.contentHandler = nil
    contentHandler(content)
  }

  override func serviceExtensionTimeWillExpire() {
    task?.cancel()
    deliver()
  }
}

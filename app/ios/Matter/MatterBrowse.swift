import Foundation
import Network

/// Finds the camera Apple's flow just opened a window on (ADR 0102): a
/// `_matterc._udp` service whose TXT `D` is the code's discriminator, on
/// this phone's network, through Bonjour (the services are listed in
/// Runner's `NSBonjourServices`; no multicast entitlement). Its IPv4
/// address goes to the hub as `host`, so a hub that can't browse
/// itself (the hub inside the app on iOS sends no multicast) needn't.
/// Nil after [timeout]: the hub then looks on its own LAN as before.
enum MatterBrowse {
  static func find(_ discriminator: MatterPayload.Discriminator, timeout: TimeInterval = 4) async
    -> String?
  {
    await withCheckedContinuation { (done: CheckedContinuation<String?, Never>) in
      let search = Search(discriminator: discriminator, done: done)
      search.start(timeout: timeout)
    }
  }

  private final class Search: @unchecked Sendable {
    let discriminator: MatterPayload.Discriminator
    let queue = DispatchQueue(label: "camstead.matter.browse")
    private var done: CheckedContinuation<String?, Never>?
    private var browser: NWBrowser?
    private var resolving: [NWConnection] = []

    init(discriminator: MatterPayload.Discriminator, done: CheckedContinuation<String?, Never>) {
      self.discriminator = discriminator
      self.done = done
    }

    func start(timeout: TimeInterval) {
      let b = NWBrowser(
        for: .bonjourWithTXTRecord(type: "_matterc._udp", domain: "local."), using: NWParameters())
      browser = b
      b.browseResultsChangedHandler = { [self] results, _ in
        for r in results {
          guard case .bonjour(let record) = r.metadata else { continue }
          var txt: [String: String] = [:]
          for (k, v) in record.dictionary { txt[k] = v }
          if MatterPayload.matches(txt: txt, discriminator) { resolve(r.endpoint) }
        }
      }
      b.stateUpdateHandler = { [self] state in
        if case .failed = state { finish(nil) }
      }
      b.start(queue: queue)
      queue.asyncAfter(deadline: .now() + timeout) { [self] in finish(nil) }
    }

    /// The service's address: a UDP "connection" is ready once the name
    /// resolves (nothing is sent), and its path names the endpoint.
    private func resolve(_ endpoint: NWEndpoint) {
      let p = NWParameters.udp
      if let ip = p.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options {
        ip.version = .v4
      }
      let c = NWConnection(to: endpoint, using: p)
      resolving.append(c)
      c.stateUpdateHandler = { [self] state in
        guard case .ready = state else { return }
        if case .hostPort(let host, let port) = c.currentPath?.remoteEndpoint,
          case .ipv4(let v4) = host
        {
          // The bytes, not the description (which may carry "%en0").
          let ip = v4.rawValue.map { String($0) }.joined(separator: ".")
          finish("\(ip):\(port.rawValue)")
        }
      }
      c.start(queue: queue)
    }

    /// On [queue]: the first answer, or nil, ends the search.
    private func finish(_ host: String?) {
      guard let d = done else { return }
      done = nil
      // The handlers hold this search: dropped, so it goes too.
      browser?.browseResultsChangedHandler = nil
      browser?.stateUpdateHandler = nil
      browser?.cancel()
      browser = nil
      for c in resolving {
        c.stateUpdateHandler = nil
        c.cancel()
      }
      resolving = []
      d.resume(returning: host)
    }
  }
}

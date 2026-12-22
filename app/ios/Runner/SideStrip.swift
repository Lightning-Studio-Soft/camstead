import Flutter
import UIKit

/// `camstead/side_strip`: the app's navigation and page actions
/// as iOS's own buttons in the strip beside the iPhone Duo's camera.
///
/// iOS lays a bar out down that strip only for UINavigationController and
/// UITabBarController ("the system doesn't adapt your controls for the
/// vertical axis" of a bare UINavigationBar: developer.apple.com/
/// documentation/uikit/uinavigationbar). So a pair of them, with nothing on
/// their pages, lies over Flutter's view as its controller's child and holds what the Dart side
/// (lib/core/design/side_strip/) says is on screen: touches outside its
/// buttons go through to Flutter.
///
/// Nothing is made until iOS names an edge for the strip
/// (`verticalBarEdge`), which no other iPhone and no iPad does.
@MainActor
enum SideStripChannel {
  static let name = "camstead/side_strip"
  private static var host: AnyObject?

  static func register(with messenger: FlutterBinaryMessenger) {
    guard #available(iOS 27.1, *) else { return }
    host = SideStripHost(
      channel: SideStripLine(FlutterMethodChannel(name: name, binaryMessenger: messenger)))
  }

  /// The scene's window is ready: from here on its traits are followed.
  static func attach(to window: UIWindow?) {
    guard #available(iOS 27.1, *), let window else { return }
    (host as? SideStripHost)?.attach(to: window)
  }
}

/// The line to the Dart side. Everything sent goes through here: iOS closes
/// the engine when the scene goes away or the app is ending, and it can
/// still change a trait or finish a tap after that; a message to a closed
/// engine aborts the app.
private final class SideStripLine {
  private let channel: FlutterMethodChannel

  private var ended = false

  init(_ channel: FlutterMethodChannel) {
    self.channel = channel
    for name in [UIScene.didDisconnectNotification, UIApplication.willTerminateNotification] {
      NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) {
        [weak self] _ in self?.ended = true
      }
    }
  }

  /// A scene is there (again), with its engine.
  func open() { ended = false }

  func onCall(_ handler: @escaping FlutterMethodCallHandler) {
    channel.setMethodCallHandler(handler)
  }

  /// [answer] is called in any case, with nil when Dart can't say.
  func send(_ method: String, _ arguments: Any?, answer: ((Any?) -> Void)? = nil) {
    guard !ended else {
      answer?(nil)
      return
    }
    channel.invokeMethod(method, arguments: arguments, result: answer)
  }
}

/// One button or menu, as Dart describes it.
private struct ColumnItem {
  let id: String
  let title: String
  let symbol: String?
  let picture: Data?
  let enabled: Bool
  /// nil: none; empty: a dot; else its words.
  let badge: String?
  let isMenu: Bool
  let prominent: Bool

  init?(_ value: Any?) {
    guard let map = value as? [String: Any], let id = map["id"] as? String else { return nil }
    self.id = id
    title = map["title"] as? String ?? ""
    symbol = map["symbol"] as? String
    picture = (map["picture"] as? FlutterStandardTypedData)?.data
    enabled = map["enabled"] as? Bool ?? true
    badge = map["badge"] as? String
    isMenu = map["menu"] as? Bool ?? false
    prominent = map["prominent"] as? Bool ?? false
  }

  var image: UIImage? { Self.image(symbol: symbol, picture: picture) }

  static func image(symbol: String?, picture: Data?) -> UIImage? {
    if let symbol, let image = UIImage(systemName: symbol) { return image }
    guard let picture else { return nil }
    return UIImage(data: picture, scale: 3)?.withRenderingMode(.alwaysTemplate)
  }
}

@available(iOS 27.1, *)
@MainActor
private final class SideStripHost: NSObject {
  private let line: SideStripLine
  private weak var window: UIWindow?
  private var bars: SideStripBars?
  private var covered: CoveredSides?
  private var spoken: NSKeyValueObservation?
  private var state: [String: Any] = [:]
  private var edge = UIVerticalBarEdge.unspecified
  private var unfolded = false

  init(channel line: SideStripLine) {
    self.line = line
    super.init()
    line.onCall { [weak self] call, result in
      switch call.method {
      case "edge":
        result(self?.edgeName)
      case "unfolded":
        result(self?.unfolded ?? false)
      case "update":
        self?.state = call.arguments as? [String: Any] ?? [:]
        self?.show(animated: true)
        result(nil)
      case "closeMenu":
        self?.bars?.closeMenus()
        result(nil)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  private var edgeName: String? {
    switch edge {
    case .leading: return "left"
    case .trailing: return "right"
    default: return nil
    }
  }

  func attach(to window: UIWindow) {
    self.window = window
    line.open()
    covered = window.rootViewController.map { CoveredSides(of: $0) }
    // Held open or not: the Dart side never locks the open screen's
    // orientation.
    window.addInteraction(
      UIHingeInteraction { [weak self] _, update in
        guard let self, let hinge = update.hinge else { return }
        let now = hinge.status == .partiallyOpen || hinge.status == .fullyOpen
        guard now != self.unfolded else { return }
        self.unfolded = now
        self.line.send("unfolded", now)
      })
    window.registerForTraitChanges(UITraitCollection.systemTraitsAffectingVerticalBarEdge) {
      [weak self] (_: UIWindow, _) in self?.readEdge()
    }
    // A menu left open in the app switcher would be there before the lock.
    NotificationCenter.default.addObserver(
      forName: UIScene.didEnterBackgroundNotification, object: window.windowScene, queue: .main
    ) { [weak self] _ in MainActor.assumeIsolated { self?.bars?.closeMenus() } }
    readEdge()
  }

  private func readEdge() {
    guard let window else { return }
    let now = window.traitCollection.verticalBarEdge
    guard now != edge else { return }
    edge = now
    // An engine not up yet asks for it when it is ("edge" above).
    line.send("edge", edgeName)
    show(animated: false)
  }

  private func show(animated: Bool) {
    guard let window else { return }
    // Dart draws the bars itself where there is no strip.
    // A video on the full screen has the strip's room too ("hidden").
    guard edge != .unspecified, !state.isEmpty, state["hidden"] == nil else {
      bars?.closeMenus()
      bars?.setShown(false)
      return
    }
    guard let bars = self.bars ?? makeBars(in: window) else { return }
    self.bars = bars
    bars.setShown(true)
    bars.apply(state, animated: animated && window.windowScene?.activationState != .background)
  }

  /// The bars are the app's own controller's child, over Flutter's view: a
  /// controller without a parent gets horizontal bars (tried on the Duo's
  /// simulator), and what iOS presents later (a share sheet, the photo
  /// picker) must cover them, which a window of their own would not let it.
  private func makeBars(in window: UIWindow) -> SideStripBars? {
    guard let root = window.rootViewController else { return nil }
    let bars = SideStripBars(frame: root.view.bounds, line: line)
    root.addChild(bars.tabs)
    root.view.addSubview(bars)
    bars.tabs.didMove(toParent: root)
    // Flutter names its own elements on its view, which hides the view's
    // subviews from VoiceOver. The strip goes before them, each time.
    spoken = root.view.observe(\.accessibilityElements, options: [.initial, .new]) {
      [weak bars] _, _ in MainActor.assumeIsolated { bars?.takePlaceForVoiceOver() }
    }
    return bars
  }
}

/// What covers a whole side of the screen, given to the app as safe area: a
/// case over the closed iPhone Duo's left edge, with iOS's "Shift Left Edge"
/// on. Apple doesn't say how an app is told. A narrower window or a deeper
/// safe area reaches Flutter by itself; a region iOS calls occluded is only
/// told to a view that asks, so this one does.
///
/// An empty view as large as the controller's: UIKit runs `updateConstraints`
/// again when the regions read in it change.
@available(iOS 27.1, *)
private final class CoveredSides: UIView {
  /// A side covered deeper than this is not a case's edge: the strip and the
  /// home indicator are in the safe area already.
  private static let deepest: CGFloat = 40

  private weak var controller: UIViewController?

  init(of controller: UIViewController) {
    self.controller = controller
    super.init(frame: controller.view.bounds)
    autoresizingMask = [.flexibleWidth, .flexibleHeight]
    isUserInteractionEnabled = false
    controller.view.insertSubview(self, at: 0)
    setNeedsUpdateConstraints()
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  override class var requiresConstraintBasedLayout: Bool { true }

  override var bounds: CGRect {
    didSet { if bounds.size != oldValue.size { setNeedsUpdateConstraints() } }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    setNeedsUpdateConstraints()
  }

  override func safeAreaInsetsDidChange() {
    super.safeAreaInsetsDidChange()
    setNeedsUpdateConstraints()
  }

  override func updateConstraints() {
    super.updateConstraints()
    var sides = UIEdgeInsets.zero
    for region in reservedRegions(kind: .occlusion).map(\.frame) + simulatedCase {
      let part = region.intersection(bounds)
      // Along the side, not a camera's corner of it.
      if part.height >= bounds.height * 0.8, part.width <= Self.deepest {
        if part.minX < 1 { sides.left = max(sides.left, part.maxX) }
        if part.maxX > bounds.width - 1 { sides.right = max(sides.right, bounds.width - part.minX) }
      } else if part.width >= bounds.width * 0.8, part.height <= Self.deepest {
        if part.minY < 1 { sides.top = max(sides.top, part.maxY) }
        if part.maxY > bounds.height - 1 {
          sides.bottom = max(sides.bottom, bounds.height - part.minY)
        }
      }
    }
    // The deeper of the two, never their sum. The window's own safe area
    // doesn't have what is added here.
    guard let controller, let safe = window?.safeAreaInsets else { return }
    let more = UIEdgeInsets(
      top: max(0, sides.top - safe.top), left: max(0, sides.left - safe.left),
      bottom: max(0, sides.bottom - safe.bottom), right: max(0, sides.right - safe.right))
    if controller.additionalSafeAreaInsets != more { controller.additionalSafeAreaInsets = more }
  }

  /// The Simulator hasn't the setting: tool/duo_strip/run.sh asks for a case
  /// over the left edge (up, on its side), so many points wide.
  private var simulatedCase: [CGRect] {
    #if targetEnvironment(simulator)
      let asked = ProcessInfo.processInfo.environment["CASE_EDGE"]
      guard let edge = asked.flatMap(Double.init) else { return [] }
      let upright = bounds.height > bounds.width
      return [
        CGRect(
          x: 0, y: 0, width: upright ? edge : bounds.width, height: upright ? bounds.height : edge)
      ]
    #else
      return []
    #endif
  }
}

/// The bar controllers' views, letting every touch that isn't on a button
/// or an open menu through to the app under them.
@available(iOS 27.1, *)
private final class SideStripBars: UIView, UITabBarControllerDelegate {
  private let line: SideStripLine
  let tabs = UITabBarController()
  private var items: [String: UIBarButtonItem] = [:]
  private var described: [String: ColumnItem] = [:]
  private var shownTabs: [String] = []
  private weak var shownPage: UINavigationItem?
  private var blocked = false
  private var ink = UIColor.label

  init(frame: CGRect, line: SideStripLine) {
    self.line = line
    super.init(frame: frame)
    autoresizingMask = [.flexibleWidth, .flexibleHeight]
    backgroundColor = .clear
    tabs.delegate = self
    tabs.mode = .tabBar
    tabs.view.backgroundColor = .clear
    tabs.view.frame = bounds
    tabs.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    addSubview(tabs.view)
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) { fatalError() }

  func setShown(_ shown: Bool) {
    isHidden = !shown
  }

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    guard !blocked, let hit = super.hitTest(point, with: event) else { return nil }
    // Only a button or a tab (or something inside one) is a touch's end.
    // Everything else here covers the app: the controllers' views, which
    // have gestures of their own, and the empty pages.
    var view: UIView? = hit
    while let current = view, current !== self {
      if current is UIControl { return hit }
      view = current.superview
    }
    return nil
  }

  /// The same for a finger that explores the screen with VoiceOver: this
  /// view is over all of the app, and comes before it.
  override func accessibilityHitTest(_ point: CGPoint, event: UIEvent?) -> Any? {
    guard hitTest(point, with: event) != nil else { return nil }
    return super.accessibilityHitTest(point, event: event)
  }

  // MARK: What is in it

  func apply(_ state: [String: Any], animated: Bool) {
    if let dark = state["dark"] as? Bool {
      overrideUserInterfaceStyle = dark ? .dark : .light
    }
    if let tint = state["tint"] as? Int {
      tintColor = UIColor(argb: tint)
      tabs.view.tintColor = tintColor
      tabs.tabBar.tintColor = tintColor
    }
    if let ink = state["ink"] as? Int { self.ink = UIColor(argb: ink) }
    applyTabs(state["tabs"] as? [String: Any], animated: animated)
    applyItems(state, animated: animated)
    setBlocked(state["blocked"] as? Bool ?? false, animated: animated)
    takePlaceForVoiceOver()
  }

  private func blankPage() -> UINavigationController {
    let page = UIViewController()
    page.view.backgroundColor = .clear
    page.navigationItem.verticalBarCompressionBehavior = .prefersBarItems
    let navigation = UINavigationController(rootViewController: page)
    navigation.view.backgroundColor = .clear
    return navigation
  }

  private func applyTabs(_ value: [String: Any]?, animated: Bool) {
    let entries = (value?["items"] as? [Any] ?? []).compactMap { ColumnItem($0) }
    if !entries.isEmpty, entries.map(\.id) != shownTabs {
      shownTabs = entries.map(\.id)
      tabs.tabs = entries.map { entry in
        UITab(title: entry.title, image: entry.image, identifier: entry.id) {
          [weak self] _ in self?.blankPage() ?? UIViewController()
        }
      }
    } else if tabs.tabs.isEmpty {
      // Signed out: no tabs, but a page may still have a Back button.
      shownTabs = []
      tabs.tabs = [
        UITab(title: "", image: nil, identifier: "none") {
          [weak self] _ in self?.blankPage() ?? UIViewController()
        }
      ]
    }
    let selected = value?["selected"] as? Int ?? 0
    for (index, entry) in entries.enumerated() where index < tabs.tabs.count {
      let tab = tabs.tabs[index]
      tab.title = entry.title
      tab.image = entry.image
      tab.badgeValue = entry.badge
    }
    if value != nil, selected < tabs.tabs.count, tabs.selectedTab !== tabs.tabs[selected] {
      tabs.selectedTab = tabs.tabs[selected]
    }
    let hidden = entries.isEmpty
    if tabs.isTabBarHidden != hidden { tabs.setTabBarHidden(hidden, animated: animated) }
  }

  private var page: UINavigationItem? {
    let navigation = tabs.selectedViewController as? UINavigationController
    return navigation?.topViewController?.navigationItem
  }

  private func applyItems(_ state: [String: Any], animated: Bool) {
    guard let page else { return }
    if let before = shownPage, before !== page {
      // The same buttons can't be on two tabs' pages.
      before.leftBarButtonItems = nil
      before.rightBarButtonItems = nil
    }
    shownPage = page
    (tabs.selectedViewController as? UINavigationController)?.navigationBar.tintColor = ink
    let leading = ColumnItem(state["leading"])
    let actions = (state["actions"] as? [Any] ?? []).compactMap { ColumnItem($0) }
    let all = [leading].compactMap { $0 } + actions
    items = items.filter { id, _ in all.contains { $0.id == id } }
    let left = leading.map { [barItem($0)] } ?? []
    let right = actions.map { barItem($0) }
    if page.leftBarButtonItems ?? [] != left { page.setLeftBarButtonItems(left, animated: animated) }
    // The first of rightBarButtonItems is the rightmost, as Flutter's last.
    let reversed = Array(right.reversed())
    if page.rightBarButtonItems ?? [] != reversed {
      page.setRightBarButtonItems(reversed, animated: animated)
    }
  }

  private func barItem(_ entry: ColumnItem) -> UIBarButtonItem {
    let item: UIBarButtonItem
    if let known = items[entry.id], (known.menu != nil) == entry.isMenu {
      item = known
      let before = described[entry.id]
      // A picture comes a moment after the button it is for.
      if before?.symbol != entry.symbol || before?.picture != entry.picture {
        item.image = entry.image
      }
    } else if entry.isMenu {
      item = UIBarButtonItem(title: entry.title, image: entry.image, menu: menu(for: entry.id))
    } else {
      let id = entry.id
      item = UIBarButtonItem(
        title: entry.title, image: entry.image,
        primaryAction: UIAction(title: entry.title, image: entry.image) { [weak self] _ in
          self?.line.send("tap", id)
        })
    }
    item.title = entry.title
    item.accessibilityLabel = entry.title
    item.identifier = entry.id
    item.isEnabled = entry.enabled
    item.axisBehavior = .verticalPreferred
    item.style = entry.prominent ? .prominent : .plain
    item.visibilityPriority = entry.isMenu || entry.badge != nil ? .high : .standard
    item.badge = entry.badge.map { $0.isEmpty ? .indicator() : .string($0) }
    items[entry.id] = item
    described[entry.id] = entry
    return item
  }

  /// A menu's rows, asked of Dart each time it opens: they say what is true
  /// then (Mute or Unmute).
  private func menu(for id: String) -> UIMenu {
    UIMenu(children: [
      UIDeferredMenuElement.uncached { [weak self] done in
        guard let self else { return done([]) }
        self.line.send("menu", id) { [weak self] answer in
          let menu = answer as? [String: Any]
          guard let self, let opening = menu?["opening"] as? Int else { return done([]) }
          done((menu?["rows"] as? [[String: Any]] ?? []).map { self.row($0, of: opening) })
        }
      }
    ])
  }

  private func row(_ row: [String: Any], of opening: Int) -> UIMenuElement {
    let index = row["index"] as? Int ?? 0
    var attributes: UIMenuElement.Attributes = []
    if row["enabled"] as? Bool == false { attributes.insert(.disabled) }
    if row["destructive"] as? Bool == true { attributes.insert(.destructive) }
    return UIAction(
      title: row["title"] as? String ?? "",
      subtitle: row["subtitle"] as? String,
      image: ColumnItem.image(
        symbol: row["symbol"] as? String,
        picture: (row["picture"] as? FlutterStandardTypedData)?.data),
      attributes: attributes,
      state: row["checked"] as? Bool == true ? .on : .off
    ) { [weak self] _ in
      self?.line.send("pick", ["opening": opening, "index": index])
    }
  }

  /// Something of Flutter's lies over the page (a dialog, a sheet, a menu,
  /// any other layer). It can't reach over these, so they fade and leave the
  /// taps to it.
  private func setBlocked(_ value: Bool, animated: Bool) {
    accessibilityElementsHidden = value
    guard value != blocked else { return }
    blocked = value
    let change = { self.tabs.view.alpha = value ? 0.35 : 1 }
    guard animated else { return change() }
    UIView.animate(
      withDuration: 0.25, delay: 0, options: [.beginFromCurrentState, .curveEaseInOut],
      animations: change)
  }

  /// Closes whichever menu is open: its page is gone, or something came over
  /// it. iOS's own controls own the menus of their items.
  func closeMenus() {
    func visit(_ view: UIView) {
      (view as? UIControl)?.contextMenuInteraction?.dismissMenu()
      for case let menu as UIContextMenuInteraction in view.interactions { menu.dismissMenu() }
      view.subviews.forEach(visit)
    }
    visit(self)
  }

  /// The strip before what Flutter names on its view, so that Back is the
  /// first thing VoiceOver reads. As one: iOS draws the buttons and the tabs
  /// together in a view of its own. The navigation bar and the tab bar are
  /// empty beside a camera, and naming those hid every button.
  func takePlaceForVoiceOver() {
    guard let view = superview, let elements = view.accessibilityElements else { return }
    let app = elements.filter { $0 as? UIView !== self }
    if elements.count == app.count + 1, elements.first as? UIView === self { return }
    view.accessibilityElements = [self] + app
  }

  func tabBarController(_ controller: UITabBarController, shouldSelectTab tab: UITab) -> Bool {
    // Dart shows the tab and says so back; a tap on the one on screen too.
    if shownTabs.contains(tab.identifier) { line.send("tab", tab.identifier) }
    return true
  }
}

extension UIColor {
  fileprivate convenience init(argb: Int) {
    self.init(
      red: CGFloat((argb >> 16) & 0xff) / 255, green: CGFloat((argb >> 8) & 0xff) / 255,
      blue: CGFloat(argb & 0xff) / 255, alpha: CGFloat((argb >> 24) & 0xff) / 255)
  }
}

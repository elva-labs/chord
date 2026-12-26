import AVFoundation
import LocalAuthentication
import Network
import Tauri
import UIKit
import WebKit

struct FollowArgs: Decodable {
  let channel: Channel
}

struct UncoverArgs: Decodable {
  let cover: Int32
}

struct PhoneDevice: Encodable {
  let name: String
  let camera: Bool
}

/// The phone as it is when asked.
struct PhoneState: Encodable {
  let locked: Bool
  /// Left out when the system does not say.
  let secured: Bool?
  let online: Bool
  let metered: Bool
  let identity: UInt64
}

/// The page's ground, the desktop's background token.
let ground = UIColor { traits in
  traits.userInterfaceStyle == .dark
    ? UIColor(red: 0x0E / 255, green: 0x11 / 255, blue: 0x12 / 255, alpha: 1)
    : UIColor(red: 0xF4 / 255, green: 0xF6 / 255, blue: 0xF5 / 255, alpha: 1)
}

/// Hides the page.
private class CoverController: UIViewController {
  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = ground
  }
}

/// What the iPhone's system says to the app's Rust: whether the phone is locked and has a passcode, and the network it
/// is on, asked for or followed; the cover that keeps the page out of the app switcher; and the app's page in Settings.
/// The page has no permission to call any of it; only the app's Rust does.
///
/// iOS does not tell an app that the screen went off, and suspends it seconds after it leaves the screen. So leaving
/// the screen counts as the phone locking, and the phone counts as unlocked again once the app is active, since a
/// prompt shown sooner is cancelled. A suspended app hears nothing, so all of it is asked again as the app becomes
/// active.
///
/// The page is covered from the moment its scene stops being active, which is before the system takes the app
/// switcher's picture. The prompt and the app switcher itself make the scene inactive without the app leaving the
/// screen, and that locks nothing. As the scene becomes active the plugin reports what changed and then the cover's
/// number. The Rust passes it on behind those changes, and the cover is lifted once the page has drawn what they left it
/// at.
///
/// Everything here is read and written on the main thread.
class SystemPlugin: Plugin {
  private weak var page: WKWebView?
  private var screen: PageScreen?
  private let notices = Notices()

  @objc func noticeEnvironment(_ invoke: Invoke) {
    invoke.resolve(["sandbox": Notices.sandbox])
  }

  @objc func noticeFollow(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(NoticeFollow.self)
    DispatchQueue.main.async { [self] in
      notices.follow(args)
      invoke.resolve()
    }
  }

  @objc func noticeChange(_ invoke: Invoke) throws {
    let change = try invoke.parseArgs(NoticeChange.self)
    DispatchQueue.main.async { [self] in
      if let account = change.account, let on = change.on {
        notices.saved(account, on: on)
      } else {
        notices.leave()
      }
      invoke.resolve()
    }
  }

  @objc func noticeAnswer(_ invoke: Invoke) throws {
    let answer = try invoke.parseArgs(NoticeAnswer.self)
    DispatchQueue.main.async { [self] in
      notices.answer(answer)
      invoke.resolve()
    }
  }

  private var channel: Channel?
  private var cover: UIWindow?
  /// Counts the covers laid, so a word about an earlier one does not lift the last.
  private var covers: Int32 = 0
  /// The app left the screen, or the phone locked, and has not been reported unlocked since.
  private var lockedSince = false
  /// The last certain answer reported.
  private var secured: Bool?

  /// Asked to answer once the phone is unlocked with the app on its screen.
  private var waiting: [Invoke] = []

  private let monitor = NWPathMonitor()
  private var online = false
  private var metered = false
  /// The interface and router of the last network. iOS gives a network no identity, so `identity` counts them.
  private var place: String?
  private var identity: UInt64 = 0

  override init() {
    super.init()
    let heard: [(Notification.Name, Selector)] = [
      (UIScene.willDeactivateNotification, #selector(willDeactivate)),
      (UIScene.didEnterBackgroundNotification, #selector(didEnterBackground)),
      (UIScene.willEnterForegroundNotification, #selector(willEnterForeground)),
      (UIScene.didActivateNotification, #selector(didActivate)),
      (UIApplication.protectedDataWillBecomeUnavailableNotification, #selector(reportLocked)),
      (UIApplication.protectedDataDidBecomeAvailableNotification, #selector(reportUnlocked)),
    ]
    for (name, selector) in heard {
      NotificationCenter.default.addObserver(self, selector: selector, name: name, object: nil)
    }
    monitor.pathUpdateHandler = { [weak self] path in self?.reportNetwork(path) }
    monitor.start(queue: .main)
  }

  override func load(webview: WKWebView) {
    page = webview
    // A presented document can issue speculative requests even without
    // JavaScript. Keep the viewer empty until WebKit has the rule list.
    func ready(_ view: WKWebView, success: Bool = true) {
      let source = "window.__CHORD_PAGE_READY__ = \(success); window.dispatchEvent(new Event('chord-page-ready'))"
      view.configuration.userContentController.addUserScript(
        WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true))
      view.evaluateJavaScript(source)
    }
    #if DEBUG
    ready(webview)
    #else
    let rules = #"[{"trigger":{"url-filter":"^https?://"},"action":{"type":"block"}}]"#
    func install(_ view: WKWebView, retry: Bool) {
      WKContentRuleListStore.default().compileContentRuleList(
        forIdentifier: "ChordOffline", encodedContentRuleList: rules
      ) { [weak view] list, error in
        guard let view else { return }
        guard let list else {
          NSLog("Chord could not compile the page network rules: %@", error?.localizedDescription ?? "unknown error")
          if retry { install(view, retry: false) }
          else { ready(view, success: false) }
          return
        }
        view.configuration.userContentController.add(list)
        ready(view)
      }
    }
    install(webview, retry: true)
    #endif
    screen = PageScreen(webview)
    notices.load(webview)
  }

  @objc private func willDeactivate(_ notification: Notification) {
    guard let scene = notification.object as? UIWindowScene else { return }
    covers += 1
    if cover?.windowScene !== scene {
      cover?.isHidden = true
      let window = UIWindow(windowScene: scene)
      window.rootViewController = CoverController()
      window.windowLevel = .alert + 1
      cover = window
    }
    // The keyboard is drawn above every window of the app, with its suggestions, and leaves with the key window.
    UIView.performWithoutAnimation { cover?.makeKeyAndVisible() }
    page?.accessibilityElementsHidden = true
  }

  @objc private func didEnterBackground() {
    reportLocked()
    send(["kind": "foreground", "foreground": false])
  }

  @objc private func willEnterForeground() {
    send(["kind": "foreground", "foreground": true])
  }

  @objc private func didActivate() {
    notices.active()
    reportSecured()
    reportNetwork(monitor.currentPath)
    reportUnlocked()
    guard cover?.isHidden == false else { return }
    // With no one following, the app never opened and the page has nothing to hide.
    if channel == nil { lift(covers) } else { send(["kind": "settled", "cover": covers]) }
  }

  @objc private func reportLocked() {
    lockedSince = true
    send(["kind": "lock", "locked": true])
  }

  private var usable: Bool {
    UIApplication.shared.isProtectedDataAvailable
      && UIApplication.shared.connectedScenes.contains { $0.activationState == .foregroundActive }
  }

  @objc private func reportUnlocked() {
    guard usable else { return }
    for invoke in waiting { invoke.resolve(["waited": true]) }
    waiting = []
    guard lockedSince else { return }
    lockedSince = false
    send(["kind": "lock", "locked": false])
  }

  /// An iPhone that does not say whether it has a passcode counts as locked. Reported unlocked after that, the app asks
  /// for the prompt, which it does not show before the iPhone says it has one.
  private func reportSecured() {
    guard let now = Self.passcodeSet() else { return reportLocked() }
    guard now != secured else { return }
    secured = now
    send(["kind": "secured", "secured": now])
  }

  private func reportNetwork(_ path: NWPath) {
    online = path.status == .satisfied
    metered = path.isExpensive
    if online {
      let routers = path.gateways.compactMap { gateway -> String? in
        guard case .hostPort(host: .ipv4(let address), port: _) = gateway else { return nil }
        return "\(address)"
      }
      let now = ([path.availableInterfaces.first?.name ?? ""] + routers.sorted()).joined(separator: " ")
      if place != now {
        place = now
        identity += 1
      }
    }
    send(["kind": "network", "online": online, "metered": metered, "identity": identity])
  }

  private func send(_ change: JsonObject) {
    channel?.send(change)
  }

  /// Whether the phone has a passcode, or nil when the system does not say.
  private static func passcodeSet() -> Bool? {
    var error: NSError?
    if LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) { return true }
    guard let error, error.domain == LAError.errorDomain else { return nil }
    return error.code == LAError.passcodeNotSet.rawValue ? false : nil
  }

  /// Lifts this cover once the page says it has drawn two frames. A page that failed to run the script or has not
  /// answered, as one being loaded again, is asked again each second until it does or another cover is laid.
  private func liftOnceDrawn(_ number: Int32) {
    guard number == covers, cover?.isHidden == false else { return }
    let drawn = "await new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn)))"
    page?.callAsyncJavaScript(drawn, arguments: [:], in: nil, in: .defaultClient) { [weak self] result in
      if case .success = result { self?.lift(number) }
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.liftOnceDrawn(number) }
  }

  private func lift(_ number: Int32) {
    guard number == covers else { return }
    cover?.isHidden = true
    page?.window?.makeKey()
    page?.accessibilityElementsHidden = false
  }

  @objc func state(_ invoke: Invoke) {
    let secured = Self.passcodeSet()
    DispatchQueue.main.async { [self] in
      invoke.resolve(
        PhoneState(
          locked: lockedSince || !UIApplication.shared.isProtectedDataAvailable,
          secured: secured,
          online: online,
          metered: metered,
          identity: identity))
    }
  }

  /// Answers once the phone is unlocked with the app on its screen, and says whether it was not when asked.
  @objc func unlocked(_ invoke: Invoke) {
    DispatchQueue.main.async { [self] in
      if usable { invoke.resolve(["waited": false]) } else { waiting.append(invoke) }
    }
  }

  /// iOS gives the name the owner chose only to apps Apple allows it, and the model's name to the rest.
  @objc func device(_ invoke: Invoke) {
    let camera = AVCaptureDevice.default(for: .video) != nil
    DispatchQueue.main.async { invoke.resolve(PhoneDevice(name: UIDevice.current.name, camera: camera)) }
  }

  @objc func follow(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(FollowArgs.self)
    DispatchQueue.main.async { [self] in
      channel = args.channel
      secured = Self.passcodeSet()
      invoke.resolve()
    }
  }

  /// The page has heard every change sent before this cover's number. Two frames later it has drawn them.
  @objc func uncover(_ invoke: Invoke) throws {
    let number = try invoke.parseArgs(UncoverArgs.self).cover
    DispatchQueue.main.async { [self] in
      invoke.resolve()
      liftOnceDrawn(number)
    }
  }

  /// iOS documents no address for the passcode's own page.
  @objc func openLockSettings(_ invoke: Invoke) {
    DispatchQueue.main.async {
      guard let settings = URL(string: UIApplication.openSettingsURLString) else {
        return invoke.reject("The settings have no address")
      }
      UIApplication.shared.open(settings) { opened in
        if opened { invoke.resolve() } else { invoke.reject("The settings did not open") }
      }
    }
  }
}

@_cdecl("init_plugin_chord_system")
public func initPlugin() -> Plugin {
  return SystemPlugin()
}

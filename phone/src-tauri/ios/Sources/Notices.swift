import ObjectiveC
import Tauri
import UIKit
import UserNotifications
import WebKit

struct NoticeFollow: Decodable {
  let channel: Channel
  let account: UInt64
}

struct NoticeChange: Decodable {
  let leave: Bool
}

struct NoticeAnswer: Decodable {
  let account: UInt64
  let number: Int
  let show, clear, request: Bool
  let cancel: [String]
  let refresh: UInt64?
}

/// iOS owns the alert. Only the event id crosses into the page, where the
/// unlocked account can ask for its destination. All state lives on main.
final class Notices: NSObject, UNUserNotificationCenterDelegate, WKScriptMessageHandler {
  private let center = UNUserNotificationCenter.current()
  private weak var page: WKWebView?
  private var owner: NoticeFollow?
  private var allowed = false
  private var token: String?
  private var pending: String?
  private var revision = 0
  private var number = 0
  private var presentations: [Int: (UNNotificationPresentationOptions) -> Void] = [:]
  private var renewal: Timer?
  private var cleanup: Timer?

  override init() {
    super.init()
    center.delegate = self
    hearAddress()
    hearLaunch()
  }

  /// Development profiles grant the sandbox entitlement, even for an
  /// optimized build. Store distribution strips the embedded profile.
  static var sandbox: Bool {
    #if targetEnvironment(simulator)
    return true
    #else
    guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
      let bytes = try? Data(contentsOf: url),
      let start = bytes.range(of: Data("<plist".utf8)),
      let end = bytes.range(of: Data("</plist>".utf8), in: start.lowerBound..<bytes.endIndex),
      let profile = try? PropertyListSerialization.propertyList(
        from: bytes[start.lowerBound..<end.upperBound], format: nil) as? [String: Any],
      let grants = profile["Entitlements"] as? [String: Any]
    else { return false }
    return grants["aps-environment"] as? String == "development"
    #endif
  }

  private func hearAddress() {
    guard let delegate = NSClassFromString("AppDelegate") else { return }
    let registered = #selector(UIApplicationDelegate.application(_:didRegisterForRemoteNotificationsWithDeviceToken:))
    let received: @convention(block) (AnyObject, UIApplication, Data) -> Void = { [weak self] _, _, data in
      guard let self, self.allowed, self.owner != nil else { return }
      let address = data.map { String(format: "%02x", $0) }.joined()
      guard !address.isEmpty, address != self.token else { return }
      self.token = address
      self.sync()
    }
    class_addMethod(delegate, registered, imp_implementationWithBlock(received), "v@:@@")
    let failed = #selector(UIApplicationDelegate.application(_:didFailToRegisterForRemoteNotificationsWithError:))
    let retry: @convention(block) (AnyObject, UIApplication, NSError) -> Void = { [weak self] _, _, _ in
      self?.renew(in: 60)
    }
    class_addMethod(delegate, failed, imp_implementationWithBlock(retry), "v@:@@")
  }

  /// A tap that creates a scene comes in its connection options. Leave
  /// the scene delegate's own connection and restoration intact.
  private func hearLaunch() {
    let selector = #selector(UISceneDelegate.scene(_:willConnectTo:options:))
    guard let delegate = NSClassFromString("TaoSceneDelegate"),
      let method = class_getInstanceMethod(delegate, selector) else { return }
    typealias Connect = @convention(c) (AnyObject, Selector, UIScene, UISceneSession, UIScene.ConnectionOptions) -> Void
    let connect = unsafeBitCast(method_getImplementation(method), to: Connect.self)
    let launch: @convention(block) (AnyObject, UIScene, UISceneSession, UIScene.ConnectionOptions) -> Void = {
      [weak self] object, scene, session, options in
      if let response = options.notificationResponse { self?.tap(response) }
      connect(object, selector, scene, session, options)
    }
    method_setImplementation(method, imp_implementationWithBlock(launch))
  }

  func load(_ page: WKWebView) {
    self.page = page
    page.configuration.userContentController.add(self, name: "chordNotices")
  }

  private func tellPage() {
    page?.callAsyncJavaScript("window.ChordSystem?.notices?.(allowed, pending)",
      arguments: ["allowed": allowed, "pending": pending ?? ""], in: nil, in: .page)
  }

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    guard message.frameInfo.isMainFrame, let action = message.body as? String else { return }
    switch action {
    case "ready": tellPage()
    case "allow":
      center.requestAuthorization(options: [.alert, .sound]) { [weak self] _, _ in
        DispatchQueue.main.async { self?.active() }
      }
    case "settings":
      if let url = URL(string: UIApplication.openNotificationSettingsURLString) { UIApplication.shared.open(url) }
    case "retry": active(force: true)
    default:
      if action == pending { pending = nil }
    }
  }

  func follow(_ next: NoticeFollow) {
    owner = next
    active(force: true)
  }

  func leave() {
    owner = nil
    revision += 1
    pending = nil
    token = nil
    renewal?.invalidate()
    cleanup?.invalidate()
    for done in presentations.values { done([]) }
    presentations.removeAll()
    center.removeAllDeliveredNotifications()
    tellPage()
  }

  func active(force: Bool = false) {
    revision += 1
    let asked = revision
    center.getNotificationSettings { settings in
      DispatchQueue.main.async { [self] in
        guard revision == asked else { return }
        allowed = [.authorized, .provisional, .ephemeral].contains(settings.authorizationStatus)
        tellPage()
        // Ask Apple again on return, but only renew an unchanged address
        // when due or when the phone has choices to publish.
        if !force, allowed, token != nil, renewal?.isValid == true, owner != nil {
          UIApplication.shared.registerForRemoteNotifications()
          sync(register: false)
        } else {
          token = nil
          sync()
        }
      }
    }
  }

  private func renew(in seconds: UInt64) {
    renewal?.invalidate()
    renewal = Timer.scheduledTimer(withTimeInterval: max(30, Double(seconds) * 0.9), repeats: false) {
      [weak self] _ in self?.active(force: true)
    }
  }

  private func tidyLater() {
    cleanup?.invalidate()
    cleanup = Timer.scheduledTimer(withTimeInterval: 30, repeats: false) { [weak self] _ in
      self?.sync(register: false)
    }
  }

  private func sync(register: Bool = true) {
    guard let owner, UIApplication.shared.applicationState == .active else { return }
    let asked = revision
    center.getDeliveredNotifications { list in
      DispatchQueue.main.async { [self] in
        guard revision == asked, self.owner?.account == owner.account else { return }
        let delivered = list.compactMap(Self.event)
        if !delivered.isEmpty { tidyLater() }
        guard register || !delivered.isEmpty else { return }
        number += 1
        owner.channel.send(["account": owner.account, "number": number, "allowed": allowed, "token": token,
          "delivered": delivered, "register": register])
      }
    }
  }

  func answer(_ result: NoticeAnswer) {
    guard owner?.account == result.account else { return }
    if let done = presentations.removeValue(forKey: result.number) {
      let show = allowed && result.show && !result.clear
      done(show ? [.banner, .list, .sound] : [])
      if show { tidyLater() }
    }
    if result.clear {
      token = nil
      renewal?.invalidate()
      center.removeAllDeliveredNotifications()
    } else if !result.cancel.isEmpty {
      let ended = Set(result.cancel)
      center.getDeliveredNotifications { [self] list in
        let remove = list.filter { Self.event($0).map(ended.contains) == true }
        center.removeDeliveredNotifications(withIdentifiers: remove.map { $0.request.identifier })
      }
    }
    if let seconds = result.refresh { renew(in: seconds) }
    if result.request && allowed && token == nil { UIApplication.shared.registerForRemoteNotifications() }
  }

  private static func event(_ notice: UNNotification) -> String? {
    guard let id = notice.request.content.userInfo["id"] as? String, id.utf8.count == 22,
      id.range(of: "^[A-Za-z0-9_-]{21}[AQgw]$", options: .regularExpression) != nil else { return nil }
    return id
  }

  private func tap(_ response: UNNotificationResponse) {
    guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
      let id = Self.event(response.notification) else { return }
    pending = id
    tellPage()
  }

  func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler done: @escaping () -> Void) {
    DispatchQueue.main.async { [self] in
      tap(response)
      done()
    }
  }

  func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void) {
    DispatchQueue.main.async { [self] in
      guard let owner, allowed, let id = Self.event(notification) else { return done([]) }
      number += 1
      let asked = number
      presentations[asked] = done
      owner.channel.send(["account": owner.account, "number": asked, "allowed": true, "wake": id, "delivered": [], "register": false])
      // A stalled account must not keep the system waiting.
      DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [self] in
        presentations.removeValue(forKey: asked)?([])
      }
    }
  }
}

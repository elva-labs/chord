import UIKit
import WebKit

/// The page's side of the screen, for the bridge the page has as `ChordSystem`: where the keyboard covers the page, the
/// color of the status bar's text, and the swipe from the left edge that goes back.
///
/// The page fills the screen and stays that size while the keyboard is up. Left to itself WebKit scrolls the page to
/// make room for the keyboard, which moves the page's top bar off the screen. The page pads itself instead, by the
/// height told here, as it does on Android.
class PageScreen: NSObject, WKScriptMessageHandler, UIGestureRecognizerDelegate {
  private weak var page: WKWebView?
  /// Text is selected on the page, by its last word.
  private var selecting = false

  init(_ page: WKWebView) {
    self.page = page
    super.init()
    page.backgroundColor = ground
    // The page has the whole screen from its first layout, and not only once it has asked for it.
    page.scrollView.contentInsetAdjustmentBehavior = .never
    page.configuration.userContentController.add(self, name: "chordBars")
    page.configuration.userContentController.add(self, name: "chordSelecting")
    followKeyboard(over: page)
    let back = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(swiped))
    back.edges = .left
    back.delegate = self
    page.addGestureRecognizer(back)
  }

  private func followKeyboard(over page: WKWebView) {
    let center = NotificationCenter.default
    let heard = [
      UIResponder.keyboardWillShowNotification, UIResponder.keyboardDidShowNotification,
      UIResponder.keyboardWillChangeFrameNotification, UIResponder.keyboardDidChangeFrameNotification,
      UIResponder.keyboardWillHideNotification, UIResponder.keyboardDidHideNotification,
    ]
    for name in heard {
      center.removeObserver(page, name: name, object: nil)
      center.addObserver(self, selector: #selector(keyboardMoved), name: name, object: nil)
    }
  }

  @objc private func keyboardMoved(_ notification: Notification) {
    guard let page, let window = page.window,
      let frame = notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
    else { return }
    let hides = [UIResponder.keyboardWillHideNotification, UIResponder.keyboardDidHideNotification]
    let place = page.convert(frame, from: window.screen.coordinateSpace)
    let covered = hides.contains(notification.name) ? 0 : max(0, page.bounds.maxY - max(place.minY, 0))
    page.evaluateJavaScript("window.ChordSystem?.keyboardCovers?.(\(covered))")
  }

  /// The page says whether text on it is selected, and whether it is drawn dark, which can differ from the system.
  /// Setting the window's style instead would change what the page reads as the system's own.
  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    guard message.frameInfo.isMainFrame, let said = message.body as? Bool else { return }
    if message.name == "chordSelecting" {
      selecting = said
      return
    }
    StatusBar.style = said ? .lightContent : .darkContent
    if let root = page?.window?.rootViewController { StatusBar.follow(root) }
  }

  /// Goes back once the finger is lifted, having moved nothing until then. A drag that turned up or down on its way, or
  /// came back to the edge, was not a swipe back.
  @objc private func swiped(_ swipe: UIScreenEdgePanGestureRecognizer) {
    guard swipe.state == .ended, !selecting, let page else { return }
    let moved = swipe.translation(in: page)
    guard moved.x > 60, Self.sideways(moved), swipe.velocity(in: page).x > -100 else { return }
    page.evaluateJavaScript("window.ChordSystem?.back?.()")
  }

  /// A drag along the edge scrolls, and one of a selection's handle selects. As this is the delegate's only word, the
  /// swipe recognizes alone: once a scroll or a selection has begun it does not, and once it has begun they do not.
  func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
    guard let swipe = gesture as? UIScreenEdgePanGestureRecognizer, let page else { return false }
    let heading = swipe.velocity(in: page)
    return !selecting && heading.x > 0 && Self.sideways(heading)
  }

  /// At least twice as far across as up or down.
  private static func sideways(_ way: CGPoint) -> Bool { way.x >= 2 * abs(way.y) }
}

/// The status bar's text. Its color is asked of the window's root view controller, whose class is tao's and says nothing
/// of it, so the answer is added to that class.
private enum StatusBar {
  static var style = UIStatusBarStyle.default
  private static let answer: IMP = {
    let answer: @convention(block) (UIViewController) -> Int = { _ in style.rawValue }
    return imp_implementationWithBlock(answer)
  }()

  static func follow(_ root: UIViewController) {
    class_addMethod(type(of: root), #selector(getter: UIViewController.preferredStatusBarStyle), answer, "q@:")
    root.setNeedsStatusBarAppearanceUpdate()
  }
}

// Run with swift on macOS. This window never comes on screen.
import WebKit

let app = NSApplication.shared
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700),
                      styleMask: .borderless, backing: .buffered, defer: false)
let config = WKWebViewConfiguration()
config.websiteDataStore = .nonPersistent()
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1, height: 1), configuration: config)
window.contentView!.addSubview(view)
view.isHidden = true

class Probe: NSObject, WKNavigationDelegate {
    func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
        Task { @MainActor in
            do {
                let options = WKSnapshotConfiguration()
                options.afterScreenUpdates = false
                _ = try await view.evaluateJavaScript("document.querySelector('input').value = 'draft'; location.hash = 'moved'")
                view.frame = NSRect(x: -432, y: 10, width: 400, height: 600)
                let state = try await view.evaluateJavaScript("document.querySelector('input').value + location.hash")
                precondition(state as? String == "draft#moved")
                let before = try await view.takeSnapshot(configuration: options)
                let point = view.convert(NSPoint(x: 80, y: 125), to: nil)
                let wheel = CGEvent(scrollWheelEvent2Source: nil, units: .pixel,
                                    wheelCount: 1, wheel1: -100, wheel2: 0, wheel3: 0)!
                wheel.location = CGPoint(x: point.x, y: NSScreen.screens.first!.frame.height - point.y)
                let event = NSEvent(cgEvent: wheel)!
                let start = Date()
                repeat {
                    view.scrollWheel(with: event)
                    let top = try await view.evaluateJavaScript("document.querySelector('section').scrollTop") as! Int
                    if top > 0 {
                        let after = try await view.takeSnapshot(configuration: options)
                        if before.tiffRepresentation != after.tiffRepresentation {
                            print("Inner scroll position", top)
                            exit(0)
                        }
                    }
                } while Date().timeIntervalSince(start) < 10
                fatalError("The hidden inner scroller did not move and repaint")
            } catch { fatalError(String(describing: error)) }
        }
    }
}

let probe = Probe()
view.navigationDelegate = probe
view.loadHTMLString("""
<style>
section { width:160px; height:200px; overflow:auto }
main { height:2000px; background:linear-gradient(red,blue) }
</style>
<section><main></main></section><input>
""", baseURL: nil)
DispatchQueue.main.asyncAfter(deadline: .now()+30) { fatalError("WebKit did not answer") }
app.run()

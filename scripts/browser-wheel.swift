// Pass the browser_wheel example library on macOS.
import WebKit

let library = dlopen(CommandLine.arguments[1], RTLD_NOW)!
let operate = unsafeBitCast(dlsym(library, "browser_probe")!,
                            to: (@convention(c) (UnsafeRawPointer, UInt32) -> Void).self)
let app = NSApplication.shared
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700),
                      styleMask: .borderless, backing: .buffered, defer: false)
let config = WKWebViewConfiguration()
config.websiteDataStore = .nonPersistent()
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 500, height: 500), configuration: config)
window.contentView!.addSubview(view)
view.isHidden = true
window.setFrameOrigin(NSPoint(x: -2000, y: 0))
window.orderFront(nil)
let selector = NSSelectorFromString("_setWindowOcclusionDetectionEnabled:")
if view.responds(to: selector) {
    typealias Switch = @convention(c) (AnyObject, Selector, Bool) -> Void
    unsafeBitCast(view.method(for: selector), to: Switch.self)(view, selector, false)
}

class Probe: NSObject, WKNavigationDelegate {
    func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
        Task { @MainActor in
            do {
                let options = WKSnapshotConfiguration()
                options.afterScreenUpdates = false
                _ = try await view.evaluateJavaScript("document.querySelector('input').value = 'draft'; location.hash = 'moved'; document.querySelector('section').addEventListener('scroll',()=>location.hash='scrolled',{once:true})")
                let native = UnsafeRawPointer(Unmanaged.passUnretained(view).toOpaque())
                operate(native, 0)
                precondition(!view.isHidden && view.frame.maxX < 0 && view.frame.width == 400)
                _ = try await view.callAsyncJavaScript("await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))", arguments: [:], in: nil, contentWorld: .page)
                let painted = try await view.evaluateJavaScript("document.querySelector('canvas').getContext('2d').getImageData(0,0,1,1).data[3]")
                precondition(painted as? Int == 255)
                let state = try await view.evaluateJavaScript("document.querySelector('input').value + location.hash")
                precondition(state as? String == "draft#moved")
                _ = try await view.callAsyncJavaScript("globalThis.chordCrop={route:location.href,failures:2}", arguments: [:], in: nil, contentWorld: .defaultClient)
                let before = try await view.takeSnapshot(configuration: options)
                let start = Date()
                repeat {
                    operate(native, 1)
                    let top = try await view.evaluateJavaScript("document.querySelector('section').scrollTop") as! Int
                    if top > 0 {
                        let after = try await view.takeSnapshot(configuration: options)
                        let hash = try await view.evaluateJavaScript("location.hash")
                        if before.tiffRepresentation != after.tiffRepresentation && hash as? String == "#scrolled" {
                            let follows = try await view.callAsyncJavaScript("globalThis.followScroll(); return chordCrop.route===location.href && chordCrop.failures===2", arguments: [:], in: nil, contentWorld: .defaultClient)
                            precondition(follows as? Bool == true)
                            operate(native, 2)
                            precondition(view.isHidden && view.frame.width == 500)
                            var restored: Int
                            repeat {
                                restored = try await view.evaluateJavaScript("document.querySelector('section').scrollTop") as! Int
                            } while restored != 0 && Date().timeIntervalSince(start) < 10
                            guard restored == 0 else { print("Not restored", restored); exit(1) }
                            operate(native, 0)
                            _ = try await view.evaluateJavaScript("location.hash='next'; document.querySelector('section').scrollTop=123")
                            operate(native, 2)
                            let next = try await view.evaluateJavaScript("document.querySelector('section').scrollTop")
                            guard next as? Int == 123 else { print("Restored across routes"); exit(1) }
                            print("Painted, scrolled to", top, "and restored only on the same route")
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
body { margin:0 } section { width:160px; height:100vh; overflow:auto }
main { height:2000px; background:linear-gradient(red,blue) }
</style>
<section><canvas></canvas><main></main></section><input>
<script>requestAnimationFrame(()=>document.querySelector("canvas").getContext("2d").fillRect(0,0,100,100))</script>
""", baseURL: nil)
DispatchQueue.main.asyncAfter(deadline: .now()+30) { fatalError("WebKit did not answer") }
app.run()

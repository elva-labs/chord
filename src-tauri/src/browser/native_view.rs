use chord_core::browser_stream::{Viewport, Wheel};
use objc2_app_kit::{NSEvent, NSScreen};
use objc2_core_graphics::{CGEvent, CGScrollEventUnit};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{WKContentWorld, WKWebView};

pub(super) fn script(view: &WKWebView, js: &str) {
    unsafe {
        let world = WKContentWorld::defaultClientWorld(objc2::MainThreadMarker::new().unwrap());
        view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &NSString::from_str(js),
            None,
            None,
            &world,
            None,
        );
    }
}

pub fn park(view: &WKWebView, w: f64, h: f64, paused: bool, first: bool) {
    if first {
        script(
            view,
            r#"const positions = Array.from(document.querySelectorAll("*"))
            .filter(n => n.scrollTop || n.scrollLeft || n.scrollHeight > n.clientHeight || n.scrollWidth > n.clientWidth)
            .map(n => [n, n.scrollLeft, n.scrollTop]);
            const x=scrollX,y=scrollY;
            let route=location.href;
            // Accept address changes from scrolling until the next agent command.
            let scrolled=false;
            const moved=()=>{ scrolled=true; };
            globalThis.followScroll=()=>{
                if (!scrolled || route===location.href) return;
                if (globalThis.chordCrop?.route===route) globalThis.chordCrop.route=location.href;
                route=location.href;
                scrolled=false;
            };
            globalThis.beginWheel=()=>{
                if (route===location.href) addEventListener("scroll",moved,true);
            };
            globalThis.endWheel=()=>{
                removeEventListener("scroll",moved,true);
                globalThis.followScroll();
                scrolled=false;
            };
            globalThis.restore = () => {
                globalThis.endWheel();
                delete globalThis.followScroll;
                delete globalThis.beginWheel;
                delete globalThis.endWheel;
                if (route!==location.href) return;
                for (const [node,left,top] of positions) {node.scrollLeft=left;node.scrollTop=top;}
                scrollTo({left:x,top:y,behavior:"instant"});
            };"#,
        );
    }
    let rect = NSRect::new(NSPoint::new(-w - 32., 0.), NSSize::new(w, h));
    if view.frame() != rect {
        view.setFrame(rect);
    }
    if view.isHidden() != paused {
        view.setHidden(paused);
    }
}

pub fn restore(view: &WKWebView, frame: NSRect) {
    view.setHidden(true);
    view.setFrame(frame);
    script(view, "globalThis.restore?.(); delete globalThis.restore;");
}

// A CG-backed NSEvent has no window. Its locationInWindow is the global
// point with the primary screen's Y axis flipped.
pub fn scroll(view: &WKWebView, wheel: Wheel, size: Viewport) {
    let scale = view.bounds().size.width / f64::from(size.width);
    let point = NSPoint::new(
        (f64::from(wheel.x) * scale).min((view.bounds().size.width - 1.).max(0.)),
        (f64::from(wheel.y) * scale).min((view.bounds().size.height - 1.).max(0.)),
    );
    let mut at = view.convertPoint_toView(point, None);
    let screens = NSScreen::screens(objc2::MainThreadMarker::new().unwrap());
    at.y = screens
        .firstObject()
        .map_or(0., |screen| screen.frame().size.height)
        - at.y;
    let dy = (f64::from(wheel.dy) * scale).round().clamp(-10000., 10000.) as i32;
    if let Some(event) =
        CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 1, -dy, 0, 0)
    {
        CGEvent::set_location(Some(&event), at);
        if let Some(event) = NSEvent::eventWithCGEvent(&event) {
            script(view, "globalThis.beginWheel?.()");
            view.scrollWheel(&event);
        }
    }
}

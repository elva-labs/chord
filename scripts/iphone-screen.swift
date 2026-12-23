// Wait for the text the simulator actually draws, including any line wraps.
// Fails at once when a screen on the way there shows a text that must not be
// seen, the arguments after the expected one.
import Foundation
import Vision

let image = URL(fileURLWithPath: CommandLine.arguments[2])
let expected = CommandLine.arguments[3]
let unwanted = CommandLine.arguments.dropFirst(4)
// A virtual Mac can take minutes to draw an app on a phone that just started,
// and minutes more for a prompt over it. Each new screen gets its own wait.
let wait: TimeInterval = 240
let deadline = Date().addingTimeInterval(600)
var changed = Date()
var text = ""
var drawn: String?
while Date() < min(deadline, changed.addingTimeInterval(wait)) {
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/bin/xcrun")
    capture.arguments = ["simctl", "io", CommandLine.arguments[1], "screenshot", image.path]
    try capture.run()
    capture.waitUntilExit()
    guard capture.terminationStatus == 0 else { exit(1) }

    let request = VNRecognizeTextRequest()
    // The accurate level cannot run on GitHub's virtual Macs.
    request.recognitionLevel = .fast
    try VNImageRequestHandler(url: image).perform([request])
    text = (request.results ?? []).compactMap {
        $0.topCandidates(1).first?.string
    }.joined(separator: " ")
    // The clock at the top is no new screen.
    let now = text.filter { !$0.isNumber }
    if now != drawn {
        drawn = now
        changed = Date()
        print("The screen says: \(text)")
    }
    if let seen = unwanted.first(where: text.contains) {
        print("Saw \(seen) in \(image.path) while waiting for \(expected)")
        exit(1)
    }
    if text.contains(expected) {
        exit(0)
    }
}
print("Did not see \(expected). The screen says: \(text)")
exit(1)

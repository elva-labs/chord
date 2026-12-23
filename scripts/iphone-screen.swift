// Wait for the text the simulator actually draws, including any line wraps.
import Foundation
import Vision

let image = URL(fileURLWithPath: CommandLine.arguments[2])
let expected = CommandLine.arguments[3]
// A virtual Mac can take minutes to draw an app on a phone that just started.
let deadline = Date().addingTimeInterval(240)
var text = ""
while Date() < deadline {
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
    if text.contains(expected) {
        print(text)
        exit(0)
    }
}
print("Did not see \(expected). The screen says: \(text)")
exit(1)

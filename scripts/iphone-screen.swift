// Reads the text a simulator draws, including any line wraps.
//
//   iphone-screen <device> <picture> <expected> [unwanted...]
//     Waits for the expected text, keeping the last screen in the picture.
//     Exits 1 at once when a screen on the way there shows a text that must
//     not be seen, and 2 when the expected text never came.
//   iphone-screen --picture <picture> <expected>
//     Says whether a picture shows the text.
//
// A text that begins with "=" is a whole line of the screen, and not a part
// of a longer one.
import Foundation
import Vision

func lines(of picture: URL) throws -> [String] {
    let request = VNRecognizeTextRequest()
    // The accurate level cannot run on GitHub's virtual Macs.
    request.recognitionLevel = .fast
    try VNImageRequestHandler(url: picture).perform([request])
    return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
}

func shows(_ lines: [String], _ text: String) -> Bool {
    if text.hasPrefix("=") { return lines.contains(String(text.dropFirst())) }
    return lines.joined(separator: " ").contains(text)
}

let image = URL(fileURLWithPath: CommandLine.arguments[2])
let expected = CommandLine.arguments[3]
if CommandLine.arguments[1] == "--picture" {
    let read = try lines(of: image)
    // An unread picture shows nothing, which is no answer.
    guard !read.isEmpty else { fatalError("No text in \(image.path)") }
    exit(shows(read, expected) ? 0 : 1)
}

let unwanted = CommandLine.arguments.dropFirst(4)
// A virtual Mac can take minutes to draw an app on a phone that just started,
// and minutes more for a prompt over it. Each new screen gets its own wait.
let wait: TimeInterval = 240
let deadline = Date().addingTimeInterval(600)
var changed = Date()
var read: [String] = []
var drawn: String?
while Date() < min(deadline, changed.addingTimeInterval(wait)) {
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/bin/perl")
    capture.arguments = ["-e", "alarm 60; exec @ARGV", "xcrun", "simctl", "io",
                         CommandLine.arguments[1], "screenshot", image.path]
    try capture.run()
    capture.waitUntilExit()
    // A busy virtual Mac can hang on a single screenshot.
    guard capture.terminationStatus == 0 else {
        print("The screenshot failed with status \(capture.terminationStatus)")
        Thread.sleep(forTimeInterval: 1)
        continue
    }

    read = try lines(of: image)
    let text = read.joined(separator: " | ")
    // The clock at the top is no new screen.
    let now = text.filter { !$0.isNumber }
    if now != drawn {
        drawn = now
        changed = Date()
        print("The screen says: \(text)")
    }
    if let seen = unwanted.first(where: { shows(read, $0) }) {
        print("Saw \(seen) in \(image.path) while waiting for \(expected)")
        exit(1)
    }
    if shows(read, expected) {
        exit(0)
    }
}
print("Did not see \(expected). The screen says: \(read.joined(separator: " | "))")
exit(2)

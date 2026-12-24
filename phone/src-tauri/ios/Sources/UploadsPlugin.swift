import ObjectiveC
import Tauri
import UIKit

struct UploadsFollowArgs: Decodable {
  let channel: Channel
}

struct UploadStartArgs: Decodable {
  let tag: String
  let url: String
  let method: String
  let headers: [String: String]
  let file: String
  let delay: Double
}

struct UploadCancelArgs: Decodable {
  /// None for all.
  let tags: [String]?
}

struct UploadsRestArgs: Decodable {
  let wake: UInt64
  let left: UInt64
}

/// One time iOS woke the app for its uploads.
private struct Wake {
  let number: UInt64
  /// What iOS wants called once the app is done with it.
  let done: () -> Void
  /// iOS has told all it woke the app for.
  var finished = false
}

/// The sealed messages' uploads, which iOS goes on with while the app is suspended or was ended by the system. They are
/// tasks of one background session, each a file, told apart by the tag its description holds. The app's Rust decides
/// what is sent, replaced and cancelled, and what follows from an answer; the page has no permission to call any of it.
///
/// iOS wakes the app, or starts it again, once it has made them all, and tells the app's delegate so. The delegate is
/// the window library's, which has no method for that, so the plugin gives it one. It does so as the app's plugins
/// register, before iOS makes the delegate.
///
/// The session is made as the Rust starts to follow, so that no answer comes before someone hears it. Everything here
/// is read and written on `queue`, where the session calls its delegate, apart from the times asked for on leaving.
///
/// Wakes and those times are numbered. The Rust is done with those up to the numbers it names, and one that began since
/// goes on.
class UploadsPlugin: Plugin, URLSessionDataDelegate {
  private static let identifier = "messages"
  /// No computer takes a message older than this.
  private static let longest: TimeInterval = 3 * 24 * 60 * 60
  /// The most of an answer that is kept.
  private static let answerLimit = 256 * 1024
  /// iOS ends an app that keeps it waiting for about 30 seconds.
  private static let patience: TimeInterval = 25

  private let queue = DispatchQueue(label: "chord.uploads")
  private var session: URLSession?
  private var channel: Channel?
  private var bodies: [Int: Data] = [:]

  private var wakes: [Wake] = []
  private var lastWake: UInt64 = 0
  /// The times asked for as the app left the screen. Used on the main thread alone.
  private var times: [UInt64: UIBackgroundTaskIdentifier] = [:]
  private var lastLeft: UInt64 = 0

  override init() {
    super.init()
    hearWakes()
    NotificationCenter.default.addObserver(
      self, selector: #selector(left), name: UIApplication.didEnterBackgroundNotification, object: nil)
    NotificationCenter.default.addObserver(
      self, selector: #selector(came), name: UIApplication.willEnterForegroundNotification, object: nil)
  }

  private func hearWakes() {
    let selector = #selector(UIApplicationDelegate.application(_:handleEventsForBackgroundURLSession:completionHandler:))
    let hear: @convention(block) (AnyObject, UIApplication, String, @escaping () -> Void) -> Void = {
      [weak self] _, _, identifier, done in
      guard let self, identifier == Self.identifier else { return done() }
      self.queue.async {
        self.lastWake += 1
        let number = self.lastWake
        self.wakes.append(Wake(number: number, done: done))
        // Whatever the answers bring, iOS is not kept waiting.
        self.queue.asyncAfter(deadline: .now() + Self.patience) { self.letGo { $0.number == number } }
      }
    }
    guard let delegate = NSClassFromString("AppDelegate"),
      class_addMethod(delegate, selector, imp_implementationWithBlock(hear), "v@:@@@?")
    else {
      return NSLog("chord-phone: iOS cannot say that uploads are done")
    }
  }

  /// The app has a few seconds more, in which what it is in the middle of can end.
  @objc private func left() {
    lastLeft += 1
    let number = lastLeft
    times[number] = UIApplication.shared.beginBackgroundTask(withName: "messages") { [weak self] in
      self?.endTimes { $0 == number }
    }
    queue.async { [self] in tell(["kind": "left", "left": number]) }
  }

  @objc private func came() {
    queue.async { [self] in tell(["kind": "came"]) }
  }

  /// Called on the main thread, as `left` is.
  private func endTimes(_ which: (UInt64) -> Bool) {
    for number in times.keys.filter(which) {
      guard let time = times.removeValue(forKey: number), time != .invalid else { continue }
      UIApplication.shared.endBackgroundTask(time)
    }
  }

  private func tell(_ what: JsonObject) {
    channel?.send(what)
  }

  private func letGo(_ which: (Wake) -> Bool) {
    let done = wakes.filter(which).map(\.done)
    wakes.removeAll(where: which)
    DispatchQueue.main.async { for one in done { one() } }
  }

  /// Answers with the tags of the uploads iOS has from before, and whether the app is off the screen. What changes that
  /// from then on is told.
  @objc func follow(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UploadsFollowArgs.self)
    queue.async { [self] in
      channel = args.channel
      let session = session ?? made()
      self.session = session
      DispatchQueue.main.async { [self] in
        let behind = UIApplication.shared.applicationState == .background
        session.getAllTasks { [self] all in
          queue.async { [self] in
            var tags: [String] = []
            for task in all where task.state == .running || task.state == .suspended {
              guard let tag = task.taskDescription else {
                task.cancel()
                continue
              }
              // The app ended between making it and starting it.
              if task.state == .suspended { task.resume() }
              tags.append(tag)
            }
            invoke.resolve(["tags": tags, "behind": behind])
          }
        }
      }
    }
  }

  private func made() -> URLSession {
    let how = URLSessionConfiguration.background(withIdentifier: Self.identifier)
    how.isDiscretionary = false
    how.sessionSendsLaunchEvents = true
    how.timeoutIntervalForResource = Self.longest
    how.httpCookieStorage = nil
    how.urlCredentialStorage = nil
    how.urlCache = nil
    how.httpAdditionalHeaders = ["User-Agent": "Chord"]
    let calls = OperationQueue()
    calls.underlyingQueue = queue
    calls.maxConcurrentOperationCount = 1
    return URLSession(configuration: how, delegate: self, delegateQueue: calls)
  }

  @objc func start(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UploadStartArgs.self)
    queue.async { [self] in
      guard let session, let url = URL(string: args.url) else { return invoke.reject("There is nothing to start") }
      // The file is sealed. It has to be readable while the iPhone is locked, which is also what iOS does by default.
      try? FileManager.default.setAttributes(
        [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: args.file)
      guard FileManager.default.isReadableFile(atPath: args.file) else {
        return invoke.reject("The file is not there")
      }
      var request = URLRequest(url: url)
      request.httpMethod = args.method
      for (name, value) in args.headers { request.setValue(value, forHTTPHeaderField: name) }
      let task = session.uploadTask(with: request, fromFile: URL(fileURLWithPath: args.file))
      task.taskDescription = args.tag
      if args.delay > 0 { task.earliestBeginDate = Date(timeIntervalSinceNow: args.delay) }
      task.resume()
      invoke.resolve()
    }
  }

  @objc func cancel(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UploadCancelArgs.self)
    queue.async { [self] in
      guard let session else { return invoke.resolve() }
      // The session knows of tasks the app was not told of.
      session.getAllTasks { all in
        self.queue.async {
          for task in all where args.tags.map({ $0.contains(task.taskDescription ?? "") }) ?? true {
            // Without its tag nothing is told of its end.
            task.taskDescription = nil
            task.cancel()
          }
          invoke.resolve()
        }
      }
    }
  }

  /// The Rust is done for now with what it was told up to these numbers.
  @objc func rest(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UploadsRestArgs.self)
    queue.async { [self] in
      letGo { $0.finished && $0.number <= args.wake }
      DispatchQueue.main.async { self.endTimes { $0 <= args.left } }
      invoke.resolve()
    }
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    var body = bodies[dataTask.taskIdentifier] ?? Data()
    if body.count + data.count <= Self.answerLimit { body.append(data) }
    bodies[dataTask.taskIdentifier] = body
  }

  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    let body = bodies.removeValue(forKey: task.taskIdentifier)
    guard let tag = task.taskDescription else { return }
    var done: JsonObject = ["kind": "done", "tag": tag]
    if error == nil, let answer = task.response as? HTTPURLResponse {
      done["status"] = answer.statusCode
      done["body"] = String(decoding: body ?? Data(), as: UTF8.self)
      // iOS follows redirects of a background session without asking.
      if let asked = task.originalRequest?.url, let answered = answer.url {
        done["asked"] = asked.absoluteString
        done["answered"] = answered.absoluteString
      }
    }
    tell(done)
  }

  func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
    for at in wakes.indices { wakes[at].finished = true }
    tell(["kind": "finished", "wake": lastWake])
  }
}

@_cdecl("init_plugin_chord_uploads")
public func initUploadsPlugin() -> Plugin {
  return UploadsPlugin()
}

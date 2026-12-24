import ObjectiveC
import Tauri
import UIKit

struct UploadsFollowArgs: Decodable {
  let channel: Channel
}

struct UploadStartArgs: Decodable {
  let name: String
  let url: String
  let method: String
  let headers: [String: String]
  let file: String
  let delay: Double
}

struct UploadCancelArgs: Decodable {
  let names: [String]
}

/// The sealed messages' uploads, which iOS goes on with while the app is suspended or was ended by the system. They are
/// tasks of one background session, each a file, told apart by the name its description holds. The app's Rust decides
/// what is sent and what follows from an answer; the page has no permission to call any of it.
///
/// iOS wakes the app, or starts it again, once it has made them all, and tells the app's delegate so. The delegate is
/// the window library's, which has no method for that, so the plugin gives it one. It does so as the app's plugins
/// register, before iOS makes the delegate.
///
/// The session is made as the Rust starts to follow, so that no answer comes before someone hears it. Everything here
/// is read and written on `queue`, where the session calls its delegate, apart from the time asked for on leaving.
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
  private var tasks: [String: URLSessionTask] = [:]
  private var bodies: [Int: Data] = [:]

  /// What iOS wants called once the app is done with what it was woken for.
  private var woken: [() -> Void] = []
  /// iOS has told all of that.
  private var finished = false
  /// The time asked for as the app left the screen. Used on the main thread alone.
  private var time = UIBackgroundTaskIdentifier.invalid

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
        self.woken.append(done)
        // Whatever the answers bring, iOS is not kept waiting.
        self.queue.asyncAfter(deadline: .now() + Self.patience) { self.letGo() }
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
    endTime()
    time = UIApplication.shared.beginBackgroundTask(withName: "messages") { [weak self] in self?.endTime() }
    queue.async { [self] in tell(["kind": "left"]) }
  }

  @objc private func came() {
    queue.async { [self] in tell(["kind": "came"]) }
  }

  /// Called on the main thread, as `left` is.
  private func endTime() {
    guard time != .invalid else { return }
    UIApplication.shared.endBackgroundTask(time)
    time = .invalid
  }

  private func tell(_ what: JsonObject) {
    channel?.send(what)
  }

  private func letGo() {
    let done = woken
    woken = []
    finished = false
    DispatchQueue.main.async { for one in done { one() } }
  }

  /// Answers with the names of the uploads iOS has from before, and whether the app is off the screen. What changes that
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
            for task in all where task.state == .running || task.state == .suspended {
              guard let name = task.taskDescription, tasks[name] == nil else { continue }
              tasks[name] = task
            }
            invoke.resolve(["names": Array(tasks.keys), "behind": behind])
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

  /// One that iOS has under this name stays, unless it was to wait and this one is not.
  @objc func start(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UploadStartArgs.self)
    queue.async { [self] in
      guard let session, let url = URL(string: args.url) else { return invoke.reject("There is nothing to start") }
      if let held = tasks[args.name] {
        let waits = held.earliestBeginDate.map { $0 > Date() } ?? false
        guard waits && args.delay == 0 else { return invoke.resolve() }
        drop(held, args.name)
      }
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
      task.taskDescription = args.name
      if args.delay > 0 { task.earliestBeginDate = Date(timeIntervalSinceNow: args.delay) }
      tasks[args.name] = task
      task.resume()
      invoke.resolve()
    }
  }

  @objc func cancel(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UploadCancelArgs.self)
    queue.async { [self] in
      for name in args.names { if let task = tasks[name] { drop(task, name) } }
      invoke.resolve()
    }
  }

  /// Without its name nothing is told of its end.
  private func drop(_ task: URLSessionTask, _ name: String) {
    tasks[name] = nil
    task.taskDescription = nil
    task.cancel()
  }

  /// The Rust is done for now.
  @objc func rest(_ invoke: Invoke) {
    queue.async { [self] in
      if finished { letGo() }
      DispatchQueue.main.async { self.endTime() }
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
    guard let name = task.taskDescription else { return }
    if let held = tasks[name], held.taskIdentifier != task.taskIdentifier { return }
    tasks[name] = nil
    var done: JsonObject = ["kind": "done", "name": name]
    if error == nil, let answer = task.response as? HTTPURLResponse {
      done["status"] = answer.statusCode
      done["body"] = String(decoding: body ?? Data(), as: UTF8.self)
    }
    tell(done)
  }

  func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
    finished = true
    tell(["kind": "finished"])
  }
}

@_cdecl("init_plugin_chord_uploads")
public func initUploadsPlugin() -> Plugin {
  return UploadsPlugin()
}

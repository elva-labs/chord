/// Only an answer for the current address and choices settles publication.
struct NoticeAddress {
  private(set) var token: String?
  private var registered: String?
  private var dirty = true
  private(set) var latest: Int?

  var settled: Bool { !dirty && token != nil && registered == token }

  mutating func receive(_ value: String) -> Bool {
    guard !value.isEmpty, value != token else { return false }
    token = value
    changed()
    return true
  }

  mutating func changed() {
    dirty = true
    latest = nil
  }

  mutating func sending(_ number: Int) {
    latest = number
    dirty = true
  }

  mutating func accept(_ number: Int) {
    guard number == latest else { return }
    registered = token
    dirty = false
  }
}

/// A failed lookup leaves the same alerts in place and backs off too.
struct NoticePoll {
  private var seen = Set<String>()
  private(set) var delay: Double = 30

  mutating func observe(_ delivered: Set<String>) -> Bool {
    let changed = delivered != seen
    seen = delivered
    delay = changed ? 30 : min(600, delay * 2)
    return changed
  }
}

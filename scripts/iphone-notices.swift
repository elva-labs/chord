/// Registration callbacks can arrive while a prompt has made the scene inactive.
@main
struct NoticeChecks {
  static func main() {
    var address = NoticeAddress()
    precondition(address.receive("01"))
    address.sending(1)
    address.accept(1)
    precondition(address.settled)
    precondition(address.receive("02"))
    address.accept(1)
    precondition(!address.receive("02") && !address.settled)
    address.sending(2)
    address.changed()
    address.accept(2)
    precondition(!address.settled)
    address.sending(3)
    address.accept(3)
    precondition(address.settled)

    var poll = NoticePoll()
    precondition(poll.observe(["one"]) && poll.delay == 30)
    precondition(!poll.observe(["one"]) && poll.delay == 60)
    for _ in 0..<8 { _ = poll.observe(["one"]) }
    precondition(poll.delay == 600)
    precondition(poll.observe(["two"]) && poll.delay == 30)
  }
}

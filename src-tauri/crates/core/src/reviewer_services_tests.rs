use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use serde_json::json;

use super::*;
use crate::account_store::keychain::{KeychainError, MemoryKeychain};
use crate::events::testing::Recorder;
use crate::reviewer::review;
use crate::scratch::Scratch;
use crate::Core;

const KEY: &str = "sk-stand-in-0123456789";

type Seen = Arc<Mutex<Vec<String>>>;

/// A server on this machine that answers each request by its first line,
/// and what it was sent.
fn serve(answer: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, Seen) {
    serve_as("application/json; charset=utf-8", answer)
}

/// The same, with bodies said to be of another kind.
fn serve_as(
    kind: &'static str,
    answer: impl Fn(&str) -> (u16, String) + Send + 'static,
) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Seen::default();
    let kept = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            while !request.ends_with("\r\n\r\n") {
                if reader.read_line(&mut request).unwrap_or(0) == 0 {
                    break;
                }
            }
            let length = request
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map_or(0, |(_, value)| value.trim().parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let first = request.lines().next().unwrap_or_default().to_owned();
            request.push_str(&String::from_utf8(body).unwrap());
            held(&kept).push(request);
            let (status, body) = answer(&first);
            let place = if (300..400).contains(&status) {
                format!("Location: {body}\r\n")
            } else {
                String::new()
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Status\r\n{place}Content-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (url, seen)
}

/// A machine with one service, `one`, and its keychain.
struct Machine {
    list: BTreeMap<String, Service>,
    keys: Arc<Keys>,
    vars: HashMap<String, String>,
    home: Scratch,
    projects: Vec<PathBuf>,
    runs_here: fn(u16) -> bool,
}

impl Machine {
    fn new(service: Value) -> Self {
        let keys = Keys::new(None);
        keys.keep_in(MemoryKeychain::default());
        Self {
            list: BTreeMap::from([("one".into(), read("one", &service).unwrap())]),
            keys,
            vars: std::env::vars().collect(),
            home: Scratch::new("reviewer-services"),
            projects: vec![],
            runs_here: |_| false,
        }
    }

    fn services(&self) -> Services<'_> {
        Services {
            list: &self.list,
            keys: &self.keys,
            vars: &self.vars,
            home: self.home.path(),
            projects: self.projects.clone(),
            runs_here: self.runs_here,
        }
    }

    fn review_within(&self, time: Duration) -> Result<Response, AskUser> {
        self.ask("m-1", time)
    }

    fn review_with(&self, model: &str) -> Result<Response, AskUser> {
        self.ask(model, Duration::from_secs(60))
    }

    fn ask(&self, model: &str, time: Duration) -> Result<Response, AskUser> {
        let pin = Pin {
            route: "service:one".into(),
            account: None,
            model: model.into(),
            binding: self.list.get("one").map(Service::binding),
        };
        let schema = json!({"type":"object","required":["choice"],
            "properties":{"choice":{"enum":["yes","no"]}},"additionalProperties":false});
        let request = Request {
            policy: "the policy",
            input: &json!({"command":"$(touch nowhere) \"'"}),
            schema: &schema,
            deadline: Instant::now() + time,
            cancel: None,
        };
        review(&self.services(), &pin, &request)
    }

    fn review(&self) -> Result<Response, AskUser> {
        self.review_within(Duration::from_secs(60))
    }

    fn failure(&self) -> Failure {
        self.review().unwrap_err().failure
    }
}

fn openai(url: &str) -> Value {
    json!({"kind":"openai","name":"Mine","url":format!("{url}/v1/")})
}

fn ollama(url: &str) -> Value {
    json!({"kind":"ollama","name":"Mine","url":url})
}

fn chat(model: &str, content: &str) -> String {
    json!({
        "object": "chat.completion",
        "model": model,
        "choices": [{"finish_reason":"stop","message":{"role":"assistant","content":content}}],
        "usage": {"prompt_tokens":120,"completion_tokens":3,"note":"left out"},
    })
    .to_string()
}

const YES: &str = r#"{"choice":"yes"}"#;

#[test]
fn an_openai_endpoint_reviews_with_its_key() {
    let (url, seen) = serve(|_| (200, chat("m-1", &format!("```json\n{YES}\n```"))));
    let mut machine = Machine::new(openai(&url));
    let Some(Service::OpenAi(endpoint)) = machine.list.get_mut("one") else {
        panic!();
    };
    endpoint.remote_key = Some("ref".into());
    assert_eq!(machine.failure(), Failure::SignedOut);
    let given = |origin: &str| format!("{origin}\n{KEY}");
    machine
        .keys
        .put("ref", Some(given("https://elsewhere.example").as_bytes()))
        .unwrap();
    assert_eq!(machine.failure(), Failure::SignedOut);
    assert!(held(&seen).is_empty(), "the key was for another address");

    machine
        .keys
        .put("ref", Some(given(&url).as_bytes()))
        .unwrap();
    let response = machine.review().unwrap();
    assert_eq!(response.answer, json!({"choice":"yes"}));
    assert_eq!(
        response.usage,
        Some(json!({"input_tokens":120,"output_tokens":3}))
    );
    let sent = held(&seen).pop().unwrap();
    assert!(sent.starts_with("POST /v1/chat/completions "), "{sent}");
    assert!(sent.contains(&format!("Bearer {KEY}")));
    let body: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["model"], "m-1");
    assert_eq!(body["max_tokens"], 1024);
    assert!(body["messages"][0]["content"]
        .as_str()
        .unwrap()
        .starts_with("the policy"));
}

#[test]
fn an_answer_to_a_part_of_the_question_does_not_count() {
    let reply = |count: u64| {
        json!({"model":"m-1","message":{"role":"assistant","content":YES},"done":true,
            "done_reason":"stop","prompt_eval_count":count})
        .to_string()
    };
    for (count, whole) in [(3, false), (120, true), (8192, false), (7500, false)] {
        let body = reply(count);
        let (url, _) = serve(move |_| (200, body.clone()));
        let asked = Machine::new(ollama(&url)).review();
        assert_eq!(asked.is_ok(), whole, "{count}: {asked:?}");
        if let Err(why) = asked {
            assert_eq!(why.failure, Failure::Malformed);
        }
    }
    let short = chat("m-1", YES).replace("120", "3");
    let (url, _) = serve(move |_| (200, short.clone()));
    assert_eq!(Machine::new(openai(&url)).failure(), Failure::Malformed);
    let refused = r#"{"error":"the prompt exceeds the context length"}"#;
    let (url, _) = serve(move |_| (400, refused.into()));
    assert_eq!(Machine::new(ollama(&url)).failure(), Failure::Unavailable);
}

#[test]
fn a_keychain_that_is_locked_for_a_moment_is_no_missing_login() {
    let (url, seen) = serve(|_| (200, chat("m-1", YES)));
    let mut machine = Machine::new(openai(&url));
    let Some(Service::OpenAi(endpoint)) = machine.list.get_mut("one") else {
        panic!();
    };
    endpoint.remote_key = Some("ref".into());
    let chain = MemoryKeychain::default();
    machine.keys.keep_in(chain.clone());
    let key = format!("{url}\n{KEY}");
    machine.keys.put("ref", Some(key.as_bytes())).unwrap();
    chain.refuse(Some(KeychainError::Locked("locked".into())));
    assert_eq!(machine.failure(), Failure::Unavailable);
    assert!(held(&seen).is_empty());
    chain.refuse(None);
    assert!(machine.review().is_ok());
}

#[test]
fn a_redirect_is_not_followed() {
    let (other, reached) = serve(|_| (200, chat("m-1", YES)));
    for status in [302, 307] {
        let to = format!("{other}/v1/chat/completions");
        let (url, _) = serve(move |_| (status, to.clone()));
        assert_eq!(Machine::new(openai(&url)).failure(), Failure::Unavailable);
    }
    assert!(held(&reached).is_empty());
}

#[test]
fn what_went_wrong_at_an_endpoint_is_told_apart() {
    let unknown = json!({"error":{"code":"model_not_found","message":KEY}}).to_string();
    let cut = chat("m-1", YES).replace("\"stop\"", "\"length\"");
    let tool = chat("m-1", YES).replace("\"role\"", "\"tool_calls\":[{}],\"role\"");
    let nameless = chat("m-1", YES).replace("\"model\"", "\"was\"");
    for (status, body, failure) in [
        (401, KEY.to_owned(), Failure::SignedOut),
        (403, "{}".into(), Failure::SignedOut),
        (404, unknown, Failure::UnknownModel),
        (404, "nothing here".into(), Failure::Unavailable),
        (429, "{}".into(), Failure::Limited),
        (503, "{}".into(), Failure::Offline),
        (504, "{}".into(), Failure::TimedOut),
        (500, "{}".into(), Failure::Unavailable),
        (200, chat("m-2", YES), Failure::AnotherModel),
        (200, nameless, Failure::Malformed),
        (200, "<html>".into(), Failure::Malformed),
        (200, cut, Failure::Malformed),
        (200, tool, Failure::Malformed),
        (200, chat("m-1", "sure, yes"), Failure::Malformed),
        (200, chat("m-1", "{}"), Failure::Malformed),
        (200, chat("m-1", &" ".repeat(9000)), Failure::Malformed),
    ] {
        let told = body.clone();
        let (url, _) = serve(move |_| (status, body.clone()));
        let why = Machine::new(openai(&url)).review().unwrap_err();
        assert_eq!(why.failure, failure, "{status} {told}");
        assert!(!why.reason.contains(KEY), "{}", why.reason);
    }
    let nobody = Machine::new(openai("http://127.0.0.1:1"));
    assert_eq!(nobody.failure(), Failure::Offline);
    // It takes the connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let why = Machine::new(openai(&url)).review_within(Duration::from_millis(300));
    assert_eq!(why.unwrap_err().failure, Failure::TimedOut);
}

#[test]
fn ollama_reviews_and_only_its_own_models_here_are_local() {
    let (url, seen) = serve(|first| {
        let body = if first.starts_with("GET /api/tags ") {
            json!({"models":[{"name":"m-1","digest":"a".repeat(64)},{"name":"big","remote_host":"https://ollama.com"},
                {"name":"other:cloud"}]})
        } else {
            json!({"model":"m-1","message":{"role":"assistant","thinking":"private","content":YES},"done":true,"done_reason":"stop",
                "prompt_eval_count":120,"eval_count":2})
        };
        (200, body.to_string())
    });
    let mut machine = Machine::new(ollama(&url));
    let response = machine.review().unwrap();
    assert_eq!(response.answer, json!({"choice":"yes"}));
    assert_eq!(
        response.usage,
        Some(json!({"input_tokens":120,"output_tokens":2}))
    );
    let sent = held(&seen).pop().unwrap();
    assert!(sent.starts_with("POST /api/chat "));
    assert!(sent.contains(r#""format":{"#));
    // It is to fail rather than judge a part of what it is sent.
    let body: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["options"]["num_ctx"], 8192);
    assert_eq!(body["think"], false);
    assert_eq!(body["truncate"], false);
    assert!(body.get("keep_alive").is_none());

    // What listens there is not Ollama, so it may hand requests on.
    let route = machine.services().routes().remove(0);
    assert_eq!(route.models, ["m-1", "big", "other:cloud"]);
    assert!(!route.local && route.local_models.is_empty());
    machine.runs_here = |_| true;
    let route = machine.services().routes().remove(0);
    assert!(!route.local);
    assert_eq!(route.local_models, ["m-1"]);
    assert_eq!(route.ollama.unwrap()["m-1"], "a".repeat(64));
    assert_eq!((route.name.as_str(), route.unavailable), ("Mine", None));

    machine.review().unwrap();
    let local = held(&seen).pop().unwrap();
    assert!(local.contains(r#""keep_alive":"3m""#));
    let cloud = Pin {
        route: "service:one".into(),
        account: None,
        model: "big".into(),
        binding: Some(machine.list["one"].binding()),
    };
    assert_eq!(machine.services().load(&cloud, &Default::default()), None);
    assert!(held(&seen).pop().unwrap().starts_with("GET /api/tags "));
    let _ = machine.review_with("big");
    let remote = held(&seen).pop().unwrap();
    assert!(remote.starts_with("POST /api/chat "));
    assert!(!remote.contains("keep_alive"));

    // No other API says where its models run.
    machine
        .list
        .insert("one".into(), read("one", &openai(&url)).unwrap());
    assert!(machine.services().routes()[0].local_models.is_empty());
}

#[test]
fn ollama_constrains_the_length_of_a_command_review_reason() {
    let (url, seen) = serve(|_| (503, "{}".into()));
    let machine = Machine::new(ollama(&url));
    let services = machine.services();
    let api = services.api(&machine.list["one"]).unwrap();
    let request = Request {
        policy: crate::command_review::POLICY,
        input: &json!({"command":"cksum sample.txt"}),
        schema: &crate::command_review::schema(),
        deadline: Instant::now() + Duration::from_secs(60),
        cancel: None,
    };
    assert_eq!(
        api.send("m-1", &request).unwrap_err().failure,
        Failure::Offline
    );
    let sent = held(&seen).pop().unwrap();
    let body: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["format"]["properties"]["reason"]["maxLength"], 160);
}

#[test]
fn an_endpoint_lists_its_models_or_those_the_user_named() {
    let mut service = openai("http://127.0.0.1:1");
    service["models"] = json!(["by-hand"]);
    for (status, body, models, failure) in [
        (
            200,
            r#"{"data":[{"id":"m-1"},{"id":"by-hand"},{"id":""}]}"#,
            vec!["by-hand", "m-1"],
            None,
        ),
        (404, "", vec!["by-hand"], None),
        (401, "", vec!["by-hand"], Some(Failure::SignedOut)),
    ] {
        let (url, seen) = serve(move |_| (status, body.to_owned()));
        service["url"] = json!(format!("{url}/v1"));
        let route = Machine::new(service.clone()).services().routes().remove(0);
        assert_eq!(route.models, models);
        assert_eq!(route.failure, failure);
        assert!(!route.local);
        assert!(held(&seen)[0].starts_with("GET /v1/models "));
    }
}

#[test]
fn an_address_holds_no_secret_and_plain_http_stays_here() {
    let with = |url: &str| read("one", &json!({"kind":"openai","name":"Mine","url":url}));
    for url in [
        "https://api.example/v1",
        "http://127.0.0.1:8080/v1",
        "http://localhost:8080",
        "http://[::1]:8080",
    ] {
        with(url).unwrap();
    }
    for url in [
        "http://api.example/v1",
        "http://192.168.1.4:8080",
        "http://localhost.example",
        "https://me:hunter2@api.example",
        "https://api.example/v1?key=hunter2",
        "file:///hunter2",
        "hunter2",
    ] {
        let why = with(url).unwrap_err();
        assert!(!why.contains("hunter2"), "{why}");
    }
    read(
        "one",
        &json!({"kind":"openai","name":"Mine","url":"http://192.168.1.4","plainHttp":true}),
    )
    .unwrap();
    let mut keyed = openai("https://api.example");
    keyed["key"] = json!("sk-hunter2");
    assert!(!read("one", &keyed).unwrap_err().contains("hunter2"));
}

/// A core of its own home, its keychain and a way to call it as another
/// machine does.
fn core(home: &Scratch) -> (Core, MemoryKeychain) {
    core_telling(home, Arc::default())
}

/// The same, telling its events to `told`.
fn core_telling(home: &Scratch, told: Arc<Recorder>) -> (Core, MemoryKeychain) {
    crate::scratch::isolate();
    let core = Core::at_home_with_registry(
        told,
        Some(home.path().to_owned()),
        crate::adapter::Registry::for_test(vec![]),
    );
    let chain = MemoryKeychain::default();
    core.keep_reviewer_keys_in(chain.clone());
    (core, chain)
}

fn call(core: &Core, method: &str, params: Value) -> Result<Value, String> {
    crate::protocol::dispatch(core, method, params, |_| unreachable!())
}

#[test]
fn a_service_and_its_key_are_changed_together() {
    let home = Scratch::new("reviewer-commands");
    let (core, chain) = core(&home);
    let file = settings::settings_path(home.path());
    let service = json!({"kind":"openai","name":"Mine","url":"https://api.example/v1"});
    let added = call(
        &core,
        "reviewer_service_add",
        json!({"service":service,"key":KEY}),
    )
    .unwrap();
    assert_eq!(added["keyed"], true);
    assert!(added.get("key").is_none());
    let id = added["id"].as_str().unwrap();
    assert_eq!(added["route"], format!("service:{id}"));
    assert_eq!(
        call(&core, "reviewer_services", json!({})).unwrap(),
        json!([added])
    );
    assert!(!std::fs::read_to_string(&file).unwrap().contains(KEY));
    let kept = || chain.items().into_values().next();
    let first = format!("https://api.example\n{KEY}").into_bytes();
    assert_eq!(kept(), Some(first.clone()));

    let change = |service: Value, more: Value| {
        let mut params = json!({"id":id,"service":service});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        call(&core, "reviewer_service_change", params)
    };
    // As listed, renamed: the key stays.
    let mut renamed = added.clone();
    renamed["name"] = json!("Yours");
    assert_eq!(change(renamed, json!({})).unwrap()["keyed"], true);
    assert_eq!(kept(), Some(first.clone()));
    let mut moved = service.clone();
    moved["url"] = json!("https://other.example/v1");
    assert!(change(moved.clone(), json!({})).is_err());
    let mut inside = service.clone();
    inside["key"] = json!(KEY);
    let why = change(inside, json!({})).unwrap_err();
    assert!(!why.contains(KEY));
    for bad in [json!(""), json!("two words"), json!("a\nb"), json!(5)] {
        assert!(change(service.clone(), json!({ "key": bad })).is_err());
    }
    assert_eq!(kept(), Some(first.clone()));

    // A keychain or a settings file that takes no write leaves both alone.
    chain.refuse(Some(KeychainError::Locked("locked".into())));
    assert!(change(moved.clone(), json!({"key":"new"})).is_err());
    chain.refuse(None);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "{").unwrap();
    assert!(change(moved.clone(), json!({"key":"new"})).is_err());
    std::fs::write(&file, text).unwrap();
    assert_eq!(kept(), Some(first));
    let listed = call(&core, "reviewer_services", json!({})).unwrap();
    assert_eq!(listed[0]["url"], "https://api.example/v1");

    change(moved.clone(), json!({"key":"new"})).unwrap();
    assert_eq!(kept().unwrap(), b"https://other.example\nnew");
    assert_eq!(chain.items().len(), 1);
    assert_eq!(change(moved, json!({"key":null})).unwrap()["keyed"], false);
    assert!(chain.items().is_empty());

    change(service.clone(), json!({"key":KEY})).unwrap();
    let again = json!({"service":{"kind":"bridge","name":"MINE","program":"/bin/cat"}});
    assert!(call(&core, "reviewer_service_add", again).is_err());
    let pin = json!({"route":format!("service:{id}"),"account":null,"model":"m-1",
        "binding":only_route(&core)["binding"]});
    call(&core, "reviewer_set", json!({ "pin": pin })).unwrap();
    call(&core, "reviewer_service_remove", json!({ "id": id })).unwrap();
    assert!(chain.items().is_empty());
    assert_eq!(
        call(&core, "reviewer_services", json!({})).unwrap(),
        json!([])
    );
    assert_eq!(call(&core, "reviewer_get", json!({})).unwrap(), pin);
    let request = Request {
        policy: "",
        input: &json!({}),
        schema: &json!(true),
        deadline: Instant::now() + Duration::from_secs(60),
        cancel: None,
    };
    assert_eq!(
        core.review(&request).unwrap_err().failure,
        Failure::Unavailable
    );
}

#[test]
fn an_entry_that_does_not_read_costs_only_itself() {
    let home = Scratch::new("reviewer-entries");
    let (core, _) = core(&home);
    let file = settings::settings_path(home.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let newer = json!({"kind":"telepathy","name":"Later"});
    let table = json!({
        "good": {"kind":"bridge","name":"Good","program":std::env::temp_dir().join("bridge"),"later":1},
        "newer": newer,
    });
    std::fs::write(&file, json!({ "reviewerServices": table }).to_string()).unwrap();
    let listed = call(&core, "reviewer_services", json!({})).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    call(
        &core,
        "reviewer_service_add",
        json!({"service":{"kind":"ollama","name":"Here","url":"http://127.0.0.1:11434"}}),
    )
    .unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    let table = written["reviewerServices"].as_object().unwrap();
    assert_eq!(table.len(), 3);
    assert_eq!(table["newer"], newer);
    assert_eq!(table["good"]["later"], 1);
}

#[cfg(unix)]
mod bridges {
    use super::*;

    /// A machine whose bridge is a shell script of this body.
    fn bridge(script: &str) -> (Machine, PathBuf) {
        let mut machine = Machine::new(json!({"kind":"bridge","name":"Mine","program":"/x"}));
        let program = machine.home.join("bridge");
        crate::executable::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        let service = json!({"kind":"bridge","name":"Mine","program":program,
            "args":["$HOME; a 'b'"],"modelArg":"--model","models":["m-1"]});
        machine
            .list
            .insert("one".into(), read("one", &service).unwrap());
        (machine, program)
    }

    #[test]
    fn a_bridge_is_given_json_and_its_arguments_as_they_are() {
        let (machine, program) = bridge(
            r#"cat > "$0.in"; printf '%s\n' "$@" > "$0.args"; ls -A > "$0.files"
printf '{"model":"m-1",\n"answer":{"choice":"yes"},"usage":{"input_tokens":4}}\n'"#,
        );
        let response = machine.review().unwrap();
        assert_eq!(response.answer, json!({"choice":"yes"}));
        assert_eq!(response.usage, Some(json!({"input_tokens":4})));
        let left =
            |end: &str| std::fs::read_to_string(format!("{}.{end}", program.display())).unwrap();
        assert_eq!(left("args"), "$HOME; a 'b'\n--model\nm-1\n");
        assert_eq!(left("files"), "");
        let given: Value = serde_json::from_str(&left("in")).unwrap();
        assert_eq!(given["version"], 1);
        assert_eq!(given["model"], "m-1");
        assert_eq!(given["policy"], "the policy");
        assert_eq!(given["input"]["command"], "$(touch nowhere) \"'");
        assert!(given["schema"].is_object() && given["timeoutMs"].is_u64());
        assert_eq!(given["maxOutputTokens"], 1024);
        let route = machine.services().routes().remove(0);
        assert!(!route.local && route.unavailable.is_none());
        assert_eq!(route.models, ["m-1"]);
    }

    #[test]
    fn what_went_wrong_in_a_bridge_is_told_apart() {
        let good = r#"{"model":"m-1","answer":{"choice":"yes"}}"#;
        for (script, failure) in [
            (
                r#"echo '{"error":"signedOut"}'; exit 1"#.to_owned(),
                Failure::SignedOut,
            ),
            (r#"echo '{"error":"offline"}'"#.into(), Failure::Offline),
            (
                r#"echo '{"error":"unknownModel"}'"#.into(),
                Failure::UnknownModel,
            ),
            (
                r#"echo '{"error":"a secret"}'"#.into(),
                Failure::Unavailable,
            ),
            (format!("echo '{good}'; exit 1"), Failure::Unavailable),
            (format!("echo '{good}{good}'"), Failure::Malformed),
            (
                good.replace("m-1", "m-2").pipe_echo(),
                Failure::AnotherModel,
            ),
            (
                good.replace("answer", "said").pipe_echo(),
                Failure::Malformed,
            ),
            (
                r#"echo '{"answer":{"choice":"yes"}}'"#.into(),
                Failure::Malformed,
            ),
            (String::new(), Failure::Malformed),
            ("exec cat /dev/zero".into(), Failure::Malformed),
        ] {
            let why = bridge(&script).0.review().unwrap_err();
            assert_eq!(why.failure, failure, "{script}");
            assert!(!why.reason.contains("secret"));
        }
        let text = r#"echo '{"model":"m-1","text":"{\"choice\":\"no\"}"}'"#;
        assert_eq!(
            bridge(text).0.review().unwrap().answer,
            json!({"choice":"no"})
        );
        let late = bridge("exec sleep 600").0;
        let why = late.review_within(Duration::from_millis(300)).unwrap_err();
        assert_eq!(why.failure, Failure::TimedOut);
    }

    trait PipeEcho {
        fn pipe_echo(&self) -> String;
    }
    impl PipeEcho for String {
        fn pipe_echo(&self) -> String {
            format!("echo '{self}'")
        }
    }

    #[test]
    fn no_bridge_is_started_from_a_project() {
        let good = r#"echo '{"model":"m-1","answer":{"choice":"yes"}}'"#;
        let (mut machine, program) = bridge(good);
        let project = machine.home.join("project");
        std::fs::create_dir(&project).unwrap();
        machine.projects = vec![project.clone(), machine.home.path().to_owned()];
        machine.review().unwrap();

        let inside = project.join("bridge");
        std::fs::copy(&program, &inside).unwrap();
        let link = machine.home.join("link");
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        for service in [
            json!({"kind":"bridge","name":"Mine","program":inside}),
            json!({"kind":"bridge","name":"Mine","program":link}),
            json!({"kind":"bridge","name":"Mine","program":"/bin/sh","args":[inside]}),
        ] {
            machine
                .list
                .insert("one".into(), read("one", &service).unwrap());
            assert_eq!(machine.failure(), Failure::Unavailable);
            assert!(machine.services().routes()[0].unavailable.is_some());
        }
        // The model and the argument before it are arguments too.
        let service = json!({"kind":"bridge","name":"Mine","program":program,"modelArg":inside});
        machine
            .list
            .insert("one".into(), read("one", &service).unwrap());
        assert_eq!(machine.failure(), Failure::Unavailable);
        let service = json!({"kind":"bridge","name":"Mine","program":program});
        machine
            .list
            .insert("one".into(), read("one", &service).unwrap());
        let why = machine.review_with(inside.to_str().unwrap()).unwrap_err();
        assert_eq!(why.failure, Failure::Unavailable);
        assert!(why.reason.contains("project"), "{}", why.reason);
        let relative = json!({"kind":"bridge","name":"Mine","program":"bin/bridge"});
        assert!(read("one", &relative).is_err());
    }
}

/// Windows PowerShell stands in for the bridge, started by its own path.
#[cfg(windows)]
#[test]
fn a_bridge_reviews_on_windows() {
    let mut machine = Machine::new(ollama("http://127.0.0.1:1"));
    let script = machine.home.join("bridge.ps1");
    std::fs::write(
        &script,
        "param([string]$Model)\n$null = [Console]::In.ReadToEnd()\n[Console]::Out.Write('{\"model\":\"' + $Model + '\",\"answer\":{\"choice\":\"yes\"}}')\n",
    )
    .unwrap();
    let service = json!({"kind":"bridge","name":"Mine","program":powershell(),
        "args":["-NoProfile","-ExecutionPolicy","Bypass","-File",script],"modelArg":"-Model"});
    machine
        .list
        .insert("one".into(), read("one", &service).unwrap());
    let response = machine.review_within(Duration::from_secs(300)).unwrap();
    assert_eq!(response.answer, json!({"choice":"yes"}));
}

#[cfg(windows)]
fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap();
    Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Each of `changes` made to `whole`, a pointer and the value put there or
/// none to take it away.
fn altered(whole: &Value, changes: &[(&str, Option<Value>)]) -> Vec<String> {
    let alter = |(at, value): &(&str, Option<Value>)| {
        let mut body = whole.clone();
        let (parent, name) = at.rsplit_once('/').unwrap();
        let parent = body.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        match value {
            Some(value) => parent.insert(name.into(), value.clone()),
            None => parent.remove(name),
        };
        body.to_string()
    };
    changes.iter().map(alter).collect()
}

#[test]
fn only_a_whole_reply_counts() {
    let null = || Some(Value::Null);
    let good: Value = serde_json::from_str(&chat("m-1", YES)).unwrap();
    let choice = good["choices"][0].clone();
    let of_openai = altered(
        &good,
        &[
            ("/object", None),
            ("/object", null()),
            ("/object", Some(json!("chat.completion.chunk"))),
            ("/error", Some(json!({"message":"cut off"}))),
            ("/choices", Some(json!([]))),
            ("/choices", Some(json!([choice, choice]))),
            ("/choices/0/error", Some(json!({"code":502}))),
            ("/choices/0/finish_reason", None),
            ("/choices/0/finish_reason", null()),
            ("/choices/0/finish_reason", Some(json!("length"))),
            ("/choices/0/message/role", None),
            ("/choices/0/message/role", null()),
            ("/choices/0/message/role", Some(json!("user"))),
        ],
    );
    let good = json!({"model":"m-1","message":{"role":"assistant","content":YES},
        "done":true,"done_reason":"stop"});
    let of_ollama = altered(
        &good,
        &[
            ("/error", Some(json!("cut off"))),
            ("/done", None),
            ("/done", null()),
            ("/done", Some(json!(false))),
            ("/done_reason", None),
            ("/done_reason", null()),
            ("/done_reason", Some(json!("length"))),
            ("/message/role", None),
            ("/message/role", null()),
        ],
    );
    let mut passed = Vec::new();
    let mut check = |kind, status, body: String, openai_too: bool| {
        let told = format!("{status} {kind} {body}");
        let (url, _) = serve_as(kind, move |_| (status, body.clone()));
        let service = if openai_too {
            openai(&url)
        } else {
            ollama(&url)
        };
        match Machine::new(service).review() {
            Err(why) if why.failure == Failure::Malformed => {}
            other => passed.push(format!("{told}: {other:?}")),
        }
    };
    const JSON: &str = "application/json";
    for body in of_openai {
        check(JSON, 200, body, true);
    }
    for body in of_ollama {
        check(JSON, 200, body, false);
    }
    for status in [201, 203, 206] {
        check(JSON, status, chat("m-1", YES), true);
        check(JSON, status, good.to_string(), false);
    }
    for kind in ["text/html", "text/event-stream"] {
        check(kind, 200, chat("m-1", YES), true);
        check(kind, 200, good.to_string(), false);
    }
    assert!(passed.is_empty(), "{passed:#?}");
}

/// The route of the one service of `core`, as a page is told it.
fn only_route(core: &Core) -> Value {
    let routes = call(core, "reviewer_routes", json!({})).unwrap();
    let ours = |route: &&Value| route["route"].as_str().unwrap().starts_with(ROUTE);
    routes
        .as_array()
        .unwrap()
        .iter()
        .find(ours)
        .unwrap()
        .clone()
}

fn reviewed(core: &Core) -> Result<Response, AskUser> {
    core.review(&Request {
        policy: "",
        input: &json!({}),
        schema: &json!(true),
        deadline: Instant::now() + Duration::from_secs(60),
        cancel: None,
    })
}

#[test]
fn a_pin_reviews_only_through_what_was_chosen() {
    let home = Scratch::new("reviewer-pin");
    let (core, _) = core(&home);
    let (url, seen) = serve(|_| (200, chat("m-1", YES)));
    let (elsewhere, reached) = serve(|_| (200, chat("m-1", YES)));
    let service = openai(&url);
    let add = json!({"service":service,"key":KEY});
    let added = call(&core, "reviewer_service_add", add).unwrap();
    let id = added["id"].as_str().unwrap();
    let change = |service: &Value, more: Value| {
        let mut params = json!({"id":id,"service":service});
        params
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        call(&core, "reviewer_service_change", params).unwrap();
    };
    let pinned = |route: &Value| json!({"route":route["route"],"account":null,"model":"m-1","binding":route["binding"]});
    let choose = |pin: &Value| call(&core, "reviewer_set", json!({ "pin": pin }));
    let first = pinned(&only_route(&core));
    let mut unbound = first.clone();
    unbound["binding"] = Value::Null;
    assert!(choose(&unbound).is_err());
    choose(&first).unwrap();
    reviewed(&core).unwrap();

    let mut renamed = service.clone();
    renamed["name"] = json!("Renamed");
    renamed["models"] = json!(["m-1"]);
    change(&renamed, json!({}));
    reviewed(&core).unwrap();
    held(&seen).clear();

    let mut path = service.clone();
    path["url"] = json!(format!("{url}/v2"));
    let bridge =
        json!({"kind":"bridge","name":"Mine","program":std::env::temp_dir().join("bridge")});
    let mut argued = bridge.clone();
    argued["args"] = json!(["--one"]);
    let mut flagged = bridge.clone();
    flagged["modelArg"] = json!("--one");
    for (service, more) in [
        (&service, json!({"key":"another-account"})),
        (&service, json!({"key":KEY})),
        (&service, json!({"key":null})),
        (&path, json!({})),
        (&openai(&elsewhere), json!({})),
        (&ollama(&url), json!({})),
        (&bridge, json!({})),
        (&argued, json!({})),
        (&flagged, json!({})),
    ] {
        let before = call(&core, "reviewer_get", json!({})).unwrap();
        change(service, more);
        let why = reviewed(&core).unwrap_err();
        assert!(why.reason.contains("choose"), "{service}: {}", why.reason);
        assert_eq!(call(&core, "reviewer_get", json!({})).unwrap(), before);
        assert!(choose(&before).is_err(), "it was chosen as it is no more");
        choose(&pinned(&only_route(&core))).unwrap();
    }
    assert!(held(&reached).iter().all(|sent| sent.starts_with("GET ")));
    assert!(held(&seen).iter().all(|sent| sent.starts_with("GET ")));
}

#[test]
fn a_key_written_in_the_settings_never_leaves_the_file() {
    let home = Scratch::new("reviewer-hand-key");
    let told = Arc::new(Recorder::default());
    let (core, _) = core_telling(&home, Arc::clone(&told));
    let file = settings::settings_path(home.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for (table, reviewer) in [
        (
            json!({"one":{"kind":"openai","name":"Mine","url":"https://api.example","key":KEY}}),
            Value::Null,
        ),
        (
            json!({"one":{"kind":"openai","name":"Mine","url":"https://api.example",
                "key":"7d444840-9dc0-11d1-b245-5ffdce74fad2"}}),
            Value::Null,
        ),
        (
            json!({"one":{"kind":"openai","name":"Mine","url":format!("https://me:{KEY}@api.example")}}),
            Value::Null,
        ),
        (json!([{ "key": KEY }]), Value::Null),
        (json!({}), json!(KEY)),
        (
            json!({}),
            json!({"route":"service:one","model":"m-1","key":KEY}),
        ),
    ] {
        let written = json!({"reviewerServices":table,"reviewer":reviewer});
        std::fs::write(&file, written.to_string()).unwrap();
        let secret = |text: &str| text.contains(KEY) || text.contains("7d444840");
        let got = serde_json::to_value(core.settings_get().unwrap()).unwrap();
        assert!(!secret(&got.to_string()), "{got}");
        let entries = got["settings"]["unreadEntries"].as_array().unwrap();
        assert_eq!(entries.len(), 1, "{got}");
        assert!(!entries[0]["reason"].as_str().unwrap().is_empty());
        let compact = got["settings"]["compact"] != true;
        core.settings_set(&json!({ "compact": compact })).unwrap();
        let events = std::mem::take(&mut *held(&told.events));
        assert!(!events.is_empty());
        for (event, payload) in events {
            assert!(!secret(&payload.to_string()), "{event}: {payload}");
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let kept: Value = serde_json::from_str(&text).unwrap();
        for field in ["reviewerServices", "reviewer"] {
            if secret(&written[field].to_string()) {
                assert_eq!(kept[field], written[field]);
            }
        }
        // A window hands back what it was told, and nothing is made of it.
        std::fs::remove_file(&file).unwrap();
        let fresh = settings::Store::new(home.path(), Arc::new(Recorder::default()));
        let handed = fresh.hand_over(&got["settings"]).unwrap();
        assert!(handed.settings.unread_entries.is_empty());
    }
}

#[test]
fn a_new_key_never_takes_the_place_of_the_old_one() {
    let home = Scratch::new("reviewer-new-key");
    let (core, chain) = core(&home);
    let service = json!({"kind":"openai","name":"Mine","url":"https://api.example/v1"});
    let add = json!({"service":service,"key":"old"});
    let added = call(&core, "reviewer_service_add", add).unwrap();
    let old = chain.items();
    chain.record_changes();
    let change = |key: Value| {
        let params = json!({"id":added["id"],"service":service,"key":key});
        call(&core, "reviewer_service_change", params)
    };
    change(json!("new")).unwrap();
    let steps: Vec<_> = chain.snapshots().iter().map(|step| step.items()).collect();
    let (name, was) = old.first_key_value().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].get(name), Some(was), "a review may still read it");
    assert_eq!(steps[0].len(), 2);
    assert!(!steps[1].contains_key(name));

    // The settings stand, and the key left behind is told of.
    chain.refuse(Some(KeychainError::Locked("locked".into())));
    let why = change(Value::Null).unwrap_err();
    assert!(why.contains(steps[1].keys().next().unwrap()), "{why}");
    let listed = call(&core, "reviewer_services", json!({})).unwrap();
    assert_eq!(listed[0]["keyed"], false);
}

#[test]
fn one_lookup_of_a_key_is_under_way_at_a_time() {
    let keys = Keys::new(None);
    let chain = MemoryKeychain::default();
    keys.keep_in(chain.clone());
    let origin = "https://api.example";
    for name in ["one", "two"] {
        let bytes = format!("{origin}\n{name}");
        keys.put(name, Some(bytes.as_bytes())).unwrap();
    }
    // The system asks the user, who does not answer yet.
    let (answer, asked) = mpsc::channel::<()>();
    let asked = Mutex::new(asked);
    chain.on_read(move |read| {
        if read == 1 {
            let _ = held(&asked).recv();
        }
    });
    let look = |name: &str, time: Duration| {
        let endpoint = Endpoint {
            name: "Mine".into(),
            url: origin.into(),
            key: None,
            remote_key: Some(name.into()),
            models: vec![],
            plain_http: false,
        };
        keys.key_for(&endpoint, origin, Instant::now() + time)
            .map(|key| key.unwrap().to_string())
            .map_err(|why| why.failure)
    };
    let (short, long) = (Duration::from_millis(100), Duration::from_secs(60));
    assert_eq!(look("one", short), Err(Failure::TimedOut));
    assert_eq!(look("one", short), Err(Failure::TimedOut));
    assert_eq!(chain.reads(), 1);
    assert_eq!(look("two", long).unwrap(), "two");
    std::thread::scope(|scope| {
        let waiting = [(); 2].map(|()| scope.spawn(|| look("one", long)));
        std::thread::sleep(Duration::from_millis(50));
        answer.send(()).unwrap();
        for one in waiting {
            assert_eq!(one.join().unwrap().unwrap(), "one");
        }
    });
    assert_eq!(chain.reads(), 2);
    assert_eq!(look("one", long).unwrap(), "one");
}

/// Answers each connection with a header that never ends.
fn drip() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            std::thread::spawn(move || {
                let mut stream = stream.unwrap();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nX-Slow: ");
                for _ in 0..600 {
                    if stream.write_all(b"x").is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }
    });
    url
}

fn late_at(url: &str) {
    let started = Instant::now();
    let why = Machine::new(openai(url)).review_within(Duration::from_millis(500));
    assert_eq!(why.unwrap_err().failure, Failure::TimedOut);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(15), "{took:?}");
}

#[test]
fn a_server_that_drips_does_not_hold_a_review_past_its_deadline() {
    late_at(&drip());
}

const PROXIED: &str = "CHORD_TEST_REVIEW_PROXIED";

/// The proxy is the environment's, so the review runs in a process of its
/// own.
#[test]
fn a_proxy_that_drips_does_not_hold_a_review_past_its_deadline() {
    if std::env::var_os(PROXIED).is_some() {
        return late_at("https://reviewer.example");
    }
    let name = std::thread::current().name().unwrap().to_owned();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args([&name, "--exact", "--nocapture"]);
    for var in [
        "ALL_PROXY",
        "all_proxy",
        "https_proxy",
        "NO_PROXY",
        "no_proxy",
    ] {
        command.env_remove(var);
    }
    let ran = command
        .env(PROXIED, "1")
        .env("HTTPS_PROXY", drip())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

#[test]
fn a_listed_model_is_no_key_and_is_local_only_where_no_entry_says_otherwise() {
    let (url, _) = serve(|_| {
        let body = json!({"models":[
            {"name":"m-1"},{"name":"m-1","remote_host":"https://ollama.com"},
            {"name":"m-2","remote_model":"big"},{"name":"m-2"},
            {"name":"m-3"},{"name":KEY},{"name":format!("say-{KEY}-back")}]});
        (200, body.to_string())
    });
    let mut machine = Machine::new(ollama(&url));
    machine.runs_here = |_| true;
    let Some(Service::Ollama(endpoint)) = machine.list.get_mut("one") else {
        panic!();
    };
    endpoint.remote_key = Some("ref".into());
    let kept = format!("{url}\n{KEY}");
    machine.keys.put("ref", Some(kept.as_bytes())).unwrap();
    let route = machine.services().routes().remove(0);
    assert_eq!(route.models, ["m-1", "m-2", "m-3"]);
    assert_eq!(route.local_models, ["m-3"]);
}

#[test]
fn the_app_and_chord_remote_each_keep_a_key_for_one_endpoint() {
    let home = Scratch::new("reviewer-two-keys");
    let (url, seen) = serve(|_| (200, chat("m-1", YES)));
    let (remote, of_remote) = core(&home);
    let (app, of_app) = core(&home);
    app.keep_reviewer_keys_as_the_app();
    let service = openai(&url);
    let add = json!({"service":service,"key":"of-app"});
    let added = call(&app, "reviewer_service_add", add).unwrap();
    let listed = |core: &Core| call(core, "reviewer_services", json!({})).unwrap()[0].clone();
    let choose = || {
        let route = only_route(&app);
        let pin =
            json!({"route":route["route"],"account":null,"model":"m-1","binding":route["binding"]});
        call(&app, "reviewer_set", json!({ "pin": pin })).unwrap();
    };
    choose();
    held(&seen).clear();
    assert_eq!(reviewed(&remote).unwrap_err().failure, Failure::SignedOut);
    assert!(held(&seen).is_empty(), "it was asked without the key");
    assert_eq!(listed(&remote)["keyed"], false);

    let given = json!({"id":added["id"],"service":service,"key":"of-remote"});
    call(&remote, "reviewer_service_change", given).unwrap();
    choose();
    for (core, key) in [(&app, "of-app"), (&remote, "of-remote")] {
        assert_eq!(listed(core)["keyed"], true);
        held(&seen).clear();
        reviewed(core).unwrap();
        assert!(held(&seen)[0].contains(&format!("Bearer {key}")));
    }
    let removed = json!({"id":added["id"],"service":service,"key":null});
    call(&remote, "reviewer_service_change", removed).unwrap();
    assert!(of_remote.items().is_empty());
    assert_eq!(of_app.items().len(), 1);
    choose();
    reviewed(&app).unwrap();
}

#[test]
fn automatic_consent_is_for_one_machine_and_one_version_of_the_endpoint() {
    let (url, seen) = serve(|_| (200, json!({"data":[{"id":"tiny"}]}).to_string()));
    let home = Scratch::new("automatic-service");
    let other = Scratch::new("automatic-other");
    let (here, _) = core(&home);
    let (there, _) = core(&other);
    let service = openai(&url);
    let added = call(
        &here,
        "reviewer_service_add",
        json!({"service":service,"key":KEY}),
    )
    .unwrap();
    let page = || call(&here, "reviewer_status", json!({})).unwrap();
    let cached = call(&here, "reviewer_status", json!({"context":{"cached":true}})).unwrap();
    assert!(cached["outage"].is_null());
    assert!(held(&seen).is_empty());
    let group = page()["routes"][0].clone();
    assert_eq!(group["models"], json!(["tiny"]));
    assert_eq!(group["recommended"], json!([]));
    let grant = &group["grant"];
    assert!(grant.is_object());
    let pin = json!({"model":"manual","route":group["route"],"binding":group["binding"]});
    call(
        &here,
        "reviewer_configure",
        json!({"change":{"choice":{"kind":"pinned","pin":pin}}}),
    )
    .unwrap();
    assert!(page()["routes"][0]["order"].is_null());
    let enable =
        json!({"change":{"choice":{"kind":"automatic"},"hosted_before":[],"hosted":[grant]}});
    assert_eq!(
        call(&there, "reviewer_configure", enable.clone()).unwrap_err(),
        "Check the accounts again and choose each login once."
    );
    call(&here, "reviewer_configure", enable.clone()).unwrap();
    let enabled = page();
    assert!(call(&here, "reviewer_configure", json!({"change":{"hosted":[]}})).is_err());
    let withdraw = json!({"change":{"hosted_before":[grant],"hosted":[]}});
    call(&here, "reviewer_configure", withdraw).unwrap();
    assert!(call(
        &here,
        "reviewer_configure",
        json!({"change":{"hosted_before":[grant],"hosted":[grant]}})
    )
    .unwrap_err()
    .contains("again"));
    call(&here, "reviewer_configure", enable.clone()).unwrap();
    assert_eq!(enabled["routes"][0]["order"], 0);
    assert_eq!(enabled["hosted"], json!([grant]));
    assert_eq!(enabled["inactive"], json!([]));
    assert_eq!(enabled["pending"], false);
    assert!(enabled["automatic"]["pin"].is_null());
    assert!(!enabled.to_string().contains(KEY));
    call(
        &here,
        "reviewer_service_change",
        json!({"id":added["id"],"service":service,"key":"replacement"}),
    )
    .unwrap();
    assert!(page()["routes"][0]["order"].is_null());
    assert!(call(&here, "reviewer_configure", enable).is_err());
    assert!(held(&seen)
        .iter()
        .all(|request| request.starts_with("GET ")));
}

#[test]
fn consent_boundary_settings_still_work_after_stopping_sessions() {
    let home = Scratch::new("reviewer-after-stop");
    let (here, _) = core(&home);
    call(&here, "sessions_stop_all", json!({})).unwrap();
    assert!(call(&here, "reviewer_status", json!({})).is_ok());
}

#[test]
fn consent_boundary_reordering_and_withdrawing_never_contact_a_provider() {
    let (url, seen) = serve(|_| (200, json!({"data":[]}).to_string()));
    let home = Scratch::new("reviewer-withdraw");
    let (here, _) = core(&home);
    for name in ["First", "Second"] {
        let mut service = openai(&url);
        service["name"] = json!(name);
        call(&here, "reviewer_service_add", json!({"service":service})).unwrap();
    }
    let page = call(&here, "reviewer_status", json!({})).unwrap();
    let a = &page["routes"][0]["grant"];
    let b = &page["routes"][1]["grant"];
    let save = |before: Value, after: Value| {
        call(
            &here,
            "reviewer_configure",
            json!({"change":{"hosted_before":before,"hosted":after}}),
        )
        .unwrap()
    };
    save(json!([]), json!([a, b]));
    held(&seen).clear();
    save(json!([a, b]), json!([b, a]));
    save(json!([b, a]), json!([]));
    assert!(held(&seen).is_empty());
}

#[test]
fn a_local_load_has_no_question_and_outlives_the_review_deadline() {
    let (started, waiting) = mpsc::channel();
    let (finish, release) = mpsc::channel();
    let (url, seen) = serve(move |line| {
        if line.starts_with("GET /api/tags ") {
            return (200, json!({"models":[{"name":"m-1"}]}).to_string());
        }
        assert!(line.starts_with("POST /api/chat "));
        started.send(()).unwrap();
        release.recv_timeout(Duration::from_secs(30)).unwrap();
        (200, json!({"model":"m-1","done":true}).to_string())
    });
    let mut machine = Machine::new(ollama(&url));
    let pin = Pin {
        route: "service:one".into(),
        account: None,
        model: "m-1".into(),
        binding: Some(machine.list["one"].binding()),
    };
    assert_eq!(
        machine.services().load(&pin, &Default::default()),
        Some(false)
    );
    assert!(held(&seen).is_empty());
    machine.runs_here = |_| true;
    std::thread::scope(|scope| {
        let load = scope.spawn(|| machine.services().load(&pin, &Default::default()));
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(
            machine.review_within(Duration::ZERO).unwrap_err().failure,
            Failure::TimedOut
        );
        finish.send(()).unwrap();
        assert_eq!(load.join().unwrap(), Some(true));
    });
    let requests = held(&seen);
    assert_eq!(requests.len(), 2);
    let load: Value = serde_json::from_str(requests[1].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(load["messages"], json!([]));
    assert_eq!(load["options"]["num_ctx"], 8192);
    assert_eq!(load["keep_alive"], "3m");
}

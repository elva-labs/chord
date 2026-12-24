use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use serde_json::json;

use super::*;
use crate::account_store::keychain::{KeychainError, MemoryKeychain};
use crate::reviewer::review;
use crate::scratch::Scratch;
use crate::Core;

const KEY: &str = "sk-stand-in-0123456789";

type Seen = Arc<Mutex<Vec<String>>>;

/// A server on this machine that answers each request by its first line,
/// and what it was sent.
fn serve(answer: impl Fn(&str) -> (u16, String) + Send + 'static) -> (String, Seen) {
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
                "HTTP/1.1 {status} Status\r\n{place}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
        let pin = Pin {
            route: "service:one".into(),
            account: None,
            model: "m-1".into(),
        };
        let schema = json!({"type":"object","required":["choice"],
            "properties":{"choice":{"enum":["yes","no"]}},"additionalProperties":false});
        let request = Request {
            policy: "the policy",
            input: &json!({"command":"$(touch nowhere) \"'"}),
            schema: &schema,
            deadline: Instant::now() + time,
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
        "model": model,
        "choices": [{"finish_reason":"stop","message":{"role":"assistant","content":content}}],
        "usage": {"prompt_tokens":12,"completion_tokens":3,"note":"left out"},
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
    endpoint.key = Some("ref".into());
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
        Some(json!({"input_tokens":12,"output_tokens":3}))
    );
    let sent = held(&seen).pop().unwrap();
    assert!(sent.starts_with("POST /v1/chat/completions "), "{sent}");
    assert!(sent.contains(&format!("Bearer {KEY}")));
    let body: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body["model"], "m-1");
    assert!(body["messages"][0]["content"]
        .as_str()
        .unwrap()
        .starts_with("the policy"));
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
            json!({"models":[{"name":"m-1"},{"name":"big","remote_host":"https://ollama.com"},
                {"name":"other:cloud"}]})
        } else {
            json!({"model":"m-1","message":{"content":YES},"done":true,"done_reason":"stop",
                "prompt_eval_count":7,"eval_count":2})
        };
        (200, body.to_string())
    });
    let mut machine = Machine::new(ollama(&url));
    let response = machine.review().unwrap();
    assert_eq!(
        response.usage,
        Some(json!({"input_tokens":7,"output_tokens":2}))
    );
    let sent = held(&seen).pop().unwrap();
    assert!(sent.starts_with("POST /api/chat "));
    assert!(sent.contains(r#""format":{"#));

    // What listens there is not Ollama, so it may hand requests on.
    let route = machine.services().routes().remove(0);
    assert_eq!(route.models, ["m-1", "big", "other:cloud"]);
    assert!(!route.local && route.local_models.is_empty());
    machine.runs_here = |_| true;
    let route = machine.services().routes().remove(0);
    assert!(!route.local);
    assert_eq!(route.local_models, ["m-1"]);
    assert_eq!((route.name.as_str(), route.unavailable), ("Mine", None));

    // No other API says where its models run.
    machine
        .list
        .insert("one".into(), read("one", &openai(&url)).unwrap());
    assert!(machine.services().routes()[0].local_models.is_empty());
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
    crate::scratch::isolate();
    let core = Core::at_home_with_registry(
        Arc::new(crate::events::testing::Recorder::default()),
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
    let pin = json!({"route":format!("service:{id}"),"account":null,"model":"m-1"});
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

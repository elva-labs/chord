//! Reviews over HTTP: Ollama's own API, and the chat completions many
//! servers share.
//!
//! No redirect is followed. A request to this machine goes only to a
//! loopback address, and one over plain http never goes through a proxy,
//! which would read the key. What a server writes is never shown: a
//! failure is told in Chord's own words.

use std::collections::BTreeSet;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use url::{Host, Url};
use zeroize::Zeroizing;

use super::services::{valid_model, Endpoint, Keys};
use super::{
    document, unstructured_reply, AskUser, Failure, Request, Response, OUTPUT_TOKENS, REPLY_BYTES,
};

/// The most read of an answer to a review. A model may write its thinking
/// beside a short reply.
const ANSWER_MOST: u64 = 1024 * 1024;
/// The context Ollama is to give a review, in tokens: more than the longest
/// question and answer can take.
const CONTEXT: u32 = 8192;
const KEEP_ALIVE: &str = "3m";
/// The most read of a list of models.
const LIST_MOST: u64 = 8 * 1024 * 1024;
/// The most models taken from a list.
const MODELS_MOST: usize = 4096;

/// The address of an endpoint, or why it will not do.
pub(super) fn address(endpoint: &Endpoint) -> Result<Url, String> {
    let shape = "an endpoint's url is an http or https address with a host";
    let url = Url::parse(&endpoint.url).map_err(|_| shape)?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(shape.into());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "an endpoint's url holds no login, query or fragment; its key is kept apart".into(),
        );
    }
    if url.scheme() == "http" && !endpoint.plain_http && !is_loopback(&url) {
        return Err("plain http is for this machine unless plainHttp is on".into());
    }
    Ok(url)
}

/// The scheme, host and port a key is bound to.
pub(super) fn origin(url: &Url) -> String {
    url.origin().ascii_serialization()
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// Resolves a host, and refuses `localhost` where it is not this machine.
#[derive(Debug)]
struct Here {
    only: bool,
}

impl Resolver for Here {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, config, timeout)?;
        if self.only && !addresses.iter().all(|at| at.ip().is_loopback()) {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(addresses)
    }
}

/// The models a server lists, and those of them known to run here.
#[derive(Default)]
pub(super) struct Models {
    pub digests: std::collections::HashMap<String, String>,
    pub all: Vec<String>,
    pub local: Vec<String>,
}

pub(super) struct Api<'a> {
    pub endpoint: &'a Endpoint,
    pub ollama: bool,
    pub keys: &'a Arc<Keys>,
    pub runs_here: fn(u16) -> bool,
}

struct Answer {
    status: u16,
    /// Whether the body is said to be JSON.
    json: bool,
    body: Vec<u8>,
}

impl Api<'_> {
    pub fn models(
        &self,
        deadline: Instant,
        cancel: Option<crate::short_lived::Cancel>,
    ) -> Result<Models, AskUser> {
        let path = if self.ollama { "api/tags" } else { "models" };
        let (answer, key) = self.call(path, None, (deadline, cancel.as_ref()), LIST_MOST)?;
        // A server need not list its models. The user names them then.
        if !self.ollama && matches!(answer.status, 404 | 405 | 501) {
            return Ok(Models::default());
        }
        let list = answer.read(None)?;
        let (entries, id) = if self.ollama {
            (&list["models"], "name")
        } else {
            (&list["data"], "id")
        };
        let entries = entries
            .as_array()
            .ok_or_else(|| AskUser::malformed("the endpoint's list of models cannot be read"))?;
        let mut models = Models::default();
        let mut remote = BTreeSet::new();
        for entry in entries.iter().take(MODELS_MOST) {
            let Some(model) = entry[id].as_str().filter(|model| valid_model(model)) else {
                continue;
            };
            // A server may write back what it was sent.
            if key.as_ref().is_some_and(|key| model.contains(key.as_str())) {
                continue;
            }
            // Ollama hands some models on to a server of its own.
            let elsewhere = ["remote_host", "remote_model"]
                .iter()
                .any(|field| !entry[field].is_null())
                || model.ends_with("-cloud")
                || model.ends_with(":cloud");
            if elsewhere {
                remote.insert(model.to_owned());
            }
            if self.ollama {
                let digest = entry["digest"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches("sha256:");
                if models.all.iter().any(|known| known == model) {
                    models.digests.remove(model);
                } else if digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                    models.digests.insert(model.into(), digest.into());
                }
            }
            if !models.all.iter().any(|known| known == model) {
                models.all.push(model.to_owned());
            }
        }
        let here = |model: &&String| !remote.contains(*model);
        if models.all.iter().any(|model| here(&model)) && self.serves_here() {
            models.local = models.all.iter().filter(here).cloned().collect();
        }
        Ok(models)
    }

    /// Whether the endpoint is Ollama running on this machine. A server on
    /// a loopback address may hand requests on, so what listens there has
    /// to be Ollama itself. No other API says where its models run.
    fn serves_here(&self) -> bool {
        self.ollama
            && address(self.endpoint).is_ok_and(|url| {
                is_loopback(&url) && url.port_or_known_default().is_some_and(self.runs_here)
            })
    }

    /// None means the server or its catalogue is temporarily unavailable.
    fn local_model(
        &self,
        model: &str,
        deadline: Instant,
        cancel: Option<crate::short_lived::Cancel>,
    ) -> Option<bool> {
        if !self.serves_here() {
            return None;
        }
        let list = self.models(deadline, cancel).ok()?;
        list.all
            .iter()
            .any(|id| id == model)
            .then(|| list.local.iter().any(|id| id == model))
    }

    /// An empty chat loads the same context as a review without generating
    /// tokens. Only a verified local model may be loaded speculatively.
    pub(super) fn load(&self, model: &str, cancel: &crate::short_lived::Cancel) -> Option<bool> {
        if !self.ollama || !is_loopback(&address(self.endpoint).ok()?) {
            return None;
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        match self.local_model(model, deadline, Some(cancel.clone())) {
            None => return Some(false),
            Some(false) => return None,
            Some(true) => {}
        }
        let body = json!({
            "model": model, "messages": [], "stream": false,
            "options": {"num_ctx": CONTEXT}, "keep_alive": KEEP_ALIVE,
        });
        Some(
            self.call(
                "api/chat",
                Some(&body),
                (deadline, Some(cancel)),
                ANSWER_MOST,
            )
            .and_then(|(answer, _)| answer.read(Some(model)))
            .is_ok_and(|reply| reply["done"] == true && reply["model"] == model),
        )
    }

    pub fn send(&self, model: &str, request: &Request) -> Result<Response, AskUser> {
        let system = format!(
            "{}\n\nAnswer with one JSON document and nothing else. It must match this JSON schema:\n{}",
            request.policy, request.schema
        );
        let mut body = json!({
            "model": model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": request.input.to_string()},
            ],
            "stream": false,
        });
        let path = if self.ollama {
            if self.local_model(model, request.deadline, request.cancel.clone()) == Some(true) {
                body["keep_alive"] = json!(KEEP_ALIVE);
            }
            body["options"] =
                json!({"temperature": 0, "num_predict": OUTPUT_TOKENS, "num_ctx": CONTEXT});

            // Reasoning can use the entire review deadline before the verdict.
            body["think"] = json!(false);
            // A question that does not fit is refused, not cut.
            body["truncate"] = json!(false);
            body["shift"] = json!(false);
            if request.schema.is_object() {
                body["format"] = request.schema.clone();
                // Ollama can enforce the reason limit during generation.
                // Other reviewer schemas need not have a reason at all.
                if request.schema == &crate::command_review::schema() {
                    body["format"]["properties"]["reason"]["maxLength"] =
                        json!(crate::command_review::REASON_MOST);
                }
            }
            "api/chat"
        } else {
            body["max_tokens"] = json!(OUTPUT_TOKENS);
            "chat/completions"
        };
        let least = least_tokens(&body["messages"]);
        let answer = self
            .call(
                path,
                Some(&body),
                (request.deadline, request.cancel.as_ref()),
                ANSWER_MOST,
            )?
            .0
            .read(Some(model))?;
        let malformed = || AskUser::malformed("the endpoint's reply cannot be read");
        let actual = answer["model"]
            .as_str()
            .ok_or_else(|| AskUser::malformed("the endpoint did not say which model answered"))?;
        // Another model's reply is refused before it is read.
        if actual != model {
            return Err(AskUser::new(
                Failure::AnotherModel,
                "the endpoint answered with another model than the one chosen",
            ));
        }
        // An answer cut short may still hold a verdict, so everything that
        // says it is whole has to be there.
        let (message, stopped) = if self.ollama {
            if answer["done"] != true {
                return Err(malformed());
            }
            (&answer["message"], &answer["done_reason"])
        } else {
            if answer["object"] != "chat.completion" {
                return Err(malformed());
            }
            let choices = answer["choices"].as_array().ok_or_else(malformed)?;
            let [choice] = choices.as_slice() else {
                return Err(malformed());
            };
            if !choice["error"].is_null() {
                return Err(malformed());
            }
            (&choice["message"], &choice["finish_reason"])
        };
        let called = |field: &str| match &message[field] {
            Value::Null => false,
            Value::Array(calls) => !calls.is_empty(),
            _ => true,
        };
        if stopped != "stop"
            || message["role"] != "assistant"
            || !answer["error"].is_null()
            || called("tool_calls")
            || called("function_call")
            || called("refusal")
        {
            return Err(AskUser::malformed("the endpoint did not finish the review"));
        }
        // A server that cut the question may still answer the rest of it.
        let usage = self.usage(&answer);
        let read = usage
            .as_ref()
            .and_then(|usage| usage["input_tokens"].as_u64());
        let most = if self.ollama {
            u64::from(CONTEXT - OUTPUT_TOKENS)
        } else {
            u64::MAX
        };
        if read.is_some_and(|read| read < least || read > most) {
            return Err(AskUser::malformed(
                "the endpoint may not have read the whole question",
            ));
        }
        let text = message["content"].as_str().ok_or_else(malformed)?;
        if text.len() > REPLY_BYTES {
            return Err(AskUser::malformed("review reply too large"));
        }
        Ok(Response {
            model: actual.to_owned(),
            answer: unstructured_reply(text).map_err(AskUser::malformed)?,
            usage,
        })
    }

    fn usage(&self, answer: &Value) -> Option<Value> {
        let (counts, input, output) = if self.ollama {
            (answer, "prompt_eval_count", "eval_count")
        } else {
            (&answer["usage"], "prompt_tokens", "completion_tokens")
        };
        let mut usage = serde_json::Map::new();
        for (name, field) in [("input_tokens", input), ("output_tokens", output)] {
            if let Some(count) = counts[field].as_u64() {
                usage.insert(name.into(), count.into());
            }
        }
        (!usage.is_empty()).then_some(Value::Object(usage))
    }

    /// One request to the endpoint, and the key sent with it where it has
    /// one. The answer is waited for no longer than to the deadline,
    /// whatever the request is doing by then. Nothing is sent for a review
    /// nobody waits for.
    fn call(
        &self,
        path: &str,
        body: Option<&Value>,
        (deadline, cancel): (Instant, Option<&crate::short_lived::Cancel>),
        most: u64,
    ) -> Result<(Answer, Option<Zeroizing<String>>), AskUser> {
        let cancelled = || cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst));
        if cancelled() {
            return Err(AskUser::timed_out());
        }
        let base = address(self.endpoint)?;
        let key = self.keys.key_for(self.endpoint, &origin(&base), deadline)?;
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || cancelled() {
            return Err(AskUser::timed_out());
        }
        let url = format!("{}/{path}", base.as_str().trim_end_matches('/'));
        let agent = agent(&base, left);
        let authorization = key
            .as_ref()
            .map(|key| -> Result<_, AskUser> {
                let bearer = Zeroizing::new(format!("Bearer {}", key.as_str()));
                let mut value = ureq::http::HeaderValue::from_str(&bearer)
                    .map_err(|_| "the endpoint's key cannot be sent")?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        let body = body.map(Value::to_string);
        let (sender, answered) = mpsc::channel();
        let asking = agent.clone();
        std::thread::spawn(move || {
            let _ = sender.send(exchange(&asking, &url, body, authorization, most));
        });
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match answered.recv_timeout(left.min(Duration::from_millis(50))) {
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline && !cancelled() => {
                    continue
                }
                Ok(answer) => return Ok((answer?, key)),
                Err(RecvTimeoutError::Timeout) => {
                    // Closes the connection, which ends the thread.
                    agent.shutdown();
                    return Err(AskUser::timed_out());
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("the endpoint could not be asked".into())
                }
            }
        }
    }
}

/// The fewest tokens a model may make of the messages: one for each word,
/// with no more than sixteen characters in one.
fn least_tokens(messages: &Value) -> u64 {
    let texts = messages.as_array().into_iter().flatten();
    texts
        .filter_map(|message| message["content"].as_str())
        .flat_map(str::split_whitespace)
        .map(|word| word.len().div_ceil(16) as u64)
        .sum()
}

fn exchange(
    agent: &ureq::Agent,
    url: &str,
    body: Option<String>,
    authorization: Option<ureq::http::HeaderValue>,
    most: u64,
) -> Result<Answer, AskUser> {
    let answered = match body {
        Some(body) => {
            let mut request = agent.post(url).header("Content-Type", "application/json");
            if let Some(value) = authorization {
                request = request.header("Authorization", value);
            }
            request.send(body)
        }
        None => {
            let mut request = agent.get(url);
            if let Some(value) = authorization {
                request = request.header("Authorization", value);
            }
            request.call()
        }
    };
    let response = answered.map_err(|error| failed(&error))?;
    let status = response.status().as_u16();
    let json = response
        .body()
        .mime_type()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("application/json"));
    let body = response
        .into_body()
        .with_config()
        .limit(most)
        .read_to_vec()
        .map_err(|error| failed(&error))?;
    Ok(Answer { status, json, body })
}

fn agent(url: &Url, timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let here = is_loopback(url);
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(0)
        .http_status_as_error(false)
        .tls_config(tls)
        .user_agent("Chord");
    let config = if here || url.scheme() == "http" {
        config.proxy(None)
    } else {
        config
    };
    ureq::Agent::with_parts(config.build(), DefaultConnector::new(), Here { only: here })
}

/// Why no whole answer came. An error's own text may quote the request, so
/// it is left out.
fn failed(error: &ureq::Error) -> AskUser {
    match error {
        ureq::Error::Timeout(_) => AskUser::timed_out(),
        ureq::Error::Io(error) if error.kind() == std::io::ErrorKind::TimedOut => {
            AskUser::timed_out()
        }
        ureq::Error::BodyExceedsLimit(_) => AskUser::malformed("the endpoint's reply is too large"),
        ureq::Error::Protocol(_) | ureq::Error::Http(_) => {
            AskUser::malformed("the endpoint does not answer as an HTTP server")
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
            "no secure connection could be made to the endpoint".into()
        }
        _ => AskUser::new(Failure::Offline, "the endpoint could not be reached"),
    }
}

impl Answer {
    /// The JSON of a successful answer, or what the status says went wrong
    /// with a request, for `model` where it named one.
    fn read(self, model: Option<&str>) -> Result<Value, AskUser> {
        let json = std::str::from_utf8(&self.body)
            .ok()
            .and_then(|text| document(text).ok());
        if (200..300).contains(&self.status) {
            if self.status != 200 || !self.json {
                return Err(AskUser::malformed(
                    "the endpoint's reply is not a whole one",
                ));
            }
            return json.ok_or_else(|| {
                AskUser::malformed("the endpoint's reply is not one JSON document")
            });
        }
        let told = |failure, reason: &str| Err(AskUser::new(failure, reason));
        match self.status {
            300..=399 => told(
                Failure::Unavailable,
                "the endpoint redirects to another address, which is not followed",
            ),
            401 | 403 => told(
                Failure::SignedOut,
                "the endpoint refused the key, or needs one",
            ),
            400 | 404 if model.is_some_and(|model| names_the_model(json.as_ref(), model)) => told(
                Failure::UnknownModel,
                "the endpoint does not have the model",
            ),
            404 => told(
                Failure::Unavailable,
                "the endpoint has nothing at this address; check its url",
            ),
            408 | 504 => told(Failure::TimedOut, "the endpoint gave up on the review"),
            429 => told(Failure::Limited, "the endpoint's rate or quota is used up"),
            502 | 503 => told(Failure::Offline, "the endpoint is not serving now"),
            _ => told(Failure::Unavailable, "the endpoint refused the request"),
        }
    }
}

/// Whether an error is about the model: by the code servers share for it,
/// or by naming the model as not found.
fn names_the_model(error: Option<&Value>, model: &str) -> bool {
    let Some(error) = error.map(|body| &body["error"]) else {
        return false;
    };
    let message = error.as_str().or_else(|| error["message"].as_str());
    error["code"] == "model_not_found"
        || message.is_some_and(|text| {
            text.contains(model)
                && ["not found", "does not exist", "not exist"]
                    .iter()
                    .any(|words| text.contains(words))
        })
}

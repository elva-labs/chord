//! Reviewer identities are relative to the machine serving the request.
//! A missing account means the harness's own login, never a project default.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub route: String,
    pub account: Option<String>,
    pub model: String,
}

impl Pin {
    pub(crate) fn check(&self) -> Result<(), String> {
        for id in [Some(&self.route), self.account.as_ref(), Some(&self.model)]
            .into_iter()
            .flatten()
        {
            if id.is_empty() || id.trim() != id || id.chars().any(char::is_control) {
                return Err("invalid reviewer identifier".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct Route {
    pub route: String,
    pub account: Option<String>,
    pub local: bool,
    /// Discovery is advisory. A manual id need not be listed.
    pub models: Vec<String>,
    pub unavailable: Option<String>,
}

pub struct Request<'a> {
    pub policy: &'a str,
    pub input: &'a Value,
    pub schema: &'a Value,
    pub deadline: Instant,
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub model: String,
    pub answer: Value,
    pub usage: Option<Value>,
}

#[derive(Debug, PartialEq)]
pub struct AskUser(pub String);

/// The transport receives the exact pin even when discovery is unavailable.
pub trait Transport {
    fn routes(&self) -> Vec<Route>;
    fn send(&self, pin: &Pin, request: &Request) -> Result<Response, String>;
}

/// A text transport must consume its entire reply as one JSON document.
pub fn text_reply(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|_| "expected exactly one JSON response".into())
}

pub fn review(
    transport: &dyn Transport,
    pin: &Pin,
    request: &Request,
) -> Result<Response, AskUser> {
    pin.check().map_err(AskUser)?;
    let schema = jsonschema::validator_for(request.schema)
        .map_err(|_| AskUser("invalid reviewer schema".into()))?;
    let in_time = || {
        if Instant::now() >= request.deadline {
            Err(AskUser("review timed out".into()))
        } else {
            Ok(())
        }
    };
    in_time()?;
    let response = transport.send(pin, request);
    in_time()?;
    let response = response.map_err(AskUser)?;
    if response.model != pin.model {
        return Err(AskUser("another model answered the review".into()));
    }
    if !schema.is_valid(&response.answer) {
        return Err(AskUser("review did not match the schema".into()));
    }
    in_time()?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Fake(&'static str, &'static str);
    impl Transport for Fake {
        fn routes(&self) -> Vec<Route> {
            vec![]
        }
        fn send(&self, pin: &Pin, _: &Request) -> Result<Response, String> {
            assert_eq!(pin.model, "manual");
            Ok(Response {
                model: self.0.into(),
                answer: text_reply(self.1)?,
                usage: Some(json!({"tokens":3})),
            })
        }
    }

    #[test]
    fn only_a_timely_exact_answer_passes() {
        let pin = Pin {
            route: "fake".into(),
            account: None,
            model: "manual".into(),
        };
        let schema = json!({"type":"object","required":["choice"],"properties":{"choice":{"enum":["yes","no"]}},"additionalProperties":false});
        let mut req = Request {
            policy: "choose",
            input: &Value::Null,
            schema: &schema,
            deadline: Instant::now() + std::time::Duration::from_secs(60),
        };
        let good = r#"{"choice":"yes"}"#;
        assert_eq!(
            review(&Fake("manual", good), &pin, &req).unwrap().usage,
            Some(json!({"tokens":3}))
        );
        for bad in [
            "{}",
            r#"{"choice":"maybe"}"#,
            r#"{"choice":"yes","extra":0}"#,
            r#"{"choice":"yes"} {}"#,
            "prose",
        ] {
            assert!(review(&Fake("manual", bad), &pin, &req).is_err());
        }
        assert!(review(&Fake("other", good), &pin, &req).is_err());
        req.deadline = Instant::now();
        assert!(review(&Fake("manual", good), &pin, &req).is_err());
    }
}

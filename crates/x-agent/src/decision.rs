//! Shared choice router for X's Perplexity Decider planners.
//! The model returns choices, not text or generated actions. X builds each candidate locally,
//! validates it against the existing action registry, and treats the model's reply as a
//! label selecting one candidate. No shell command or arbitrary tool payload is accepted.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::tools::{self, Action, Reply};

#[doc(hidden)]
pub mod benchmark;
mod plans;

const MAX_CANDIDATES: usize = 12;
const MIN_CONFIDENCE: f64 = 0.85;
const MIN_MARGIN: f64 = 0.25;
const MIN_INTENT: f64 = 0.90;

/// Shared, non-generative choice router used by the free Decider models.
pub(crate) fn plan_with(
    send: &dyn Fn(&Value) -> Result<Value, String>,
    model: &str,
    text: &str,
    smart: bool,
) -> Result<Reply, String> {
    route_with(send, model, text, smart, &plans::build)
}

fn route_with(
    send: &dyn Fn(&Value) -> Result<Value, String>,
    model: &str,
    text: &str,
    smart: bool,
    build: &dyn Fn(&str) -> Result<plans::Proposals, String>,
) -> Result<Reply, String> {
    let options = match build(text) {
        Ok(plans::Proposals::Rules(actions)) => return Ok(Reply::Steps(actions)),
        Ok(plans::Proposals::Choices(options)) => options,
        Err(_) if smart => return Ok(Reply::Dictation),
        Err(error) => return Err(error),
    };
    let mut request = request(text, &options);
    request["model"] = json!(model);
    let answer = send(&request)?;
    select(&answer, &options, smart)
}

/// Small local-only circuit breaker: bad network conditions do not stall every
/// subsequent voice command. Exact local rules bypass this path entirely.
struct Circuit {
    consecutive_failures: u8,
    until: Option<Instant>,
}

impl Circuit {
    const fn new() -> Self {
        Self {
            consecutive_failures: 0,
            until: None,
        }
    }

    fn before(&mut self) -> Result<(), String> {
        if let Some(until) = self.until
            && let Some(remaining) = until.checked_duration_since(Instant::now())
        {
            return Err(format!(
                "Remote choice is cooling down (about {}s). Exact local commands still work.",
                remaining.as_secs().max(1)
            ));
        }
        self.until = None;
        Ok(())
    }

    fn success(&mut self) {
        self.consecutive_failures = 0;
        self.until = None;
    }

    fn failed(&mut self, retry_after: Option<Duration>) {
        if let Some(wait) = retry_after {
            self.until = Some(Instant::now() + wait);
            self.consecutive_failures = 0;
        } else {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            if self.consecutive_failures >= 2 {
                self.until = Some(Instant::now() + Duration::from_secs(40));
                self.consecutive_failures = 0;
            }
        }
    }
}

static CIRCUIT: Mutex<Circuit> = Mutex::new(Circuit::new());

enum NetworkFailure {
    Timeout,
    Offline,
    Other,
}

fn transport(config: &str) -> Result<String, NetworkFailure> {
    let mut child = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--max-time",
            "5",
            "--connect-timeout",
            "1",
            "--dump-header",
            "-",
            "--config",
            "-",
            "--write-out",
            "\n%{http_code}",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| NetworkFailure::Offline)?;
    if child
        .stdin
        .take()
        .ok_or(NetworkFailure::Other)?
        .write_all(config.as_bytes())
        .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(NetworkFailure::Offline);
    }
    let output = child
        .wait_with_output()
        .map_err(|_| NetworkFailure::Other)?;
    if !output.status.success() {
        return Err(match output.status.code() {
            Some(28) => NetworkFailure::Timeout,
            Some(5 | 6 | 7 | 35 | 52 | 56) => NetworkFailure::Offline,
            _ => NetworkFailure::Other,
        });
    }
    if output.stdout.len() > 64 * 1024 {
        return Err(NetworkFailure::Other);
    }
    String::from_utf8(output.stdout).map_err(|_| NetworkFailure::Other)
}

struct Response<'a> {
    status: u16,
    body: &'a str,
    retry_after: Option<Duration>,
}

fn response(wire: &str) -> Result<Response<'_>, String> {
    let (payload, status) = wire
        .rsplit_once('\n')
        .ok_or("Decision response had no HTTP status")?;
    let status = status
        .trim()
        .parse::<u16>()
        .map_err(|_| "Decision response had an invalid HTTP status")?;
    // curl -D - writes the response headers to the same stdout stream,
    // including all 1xx/proxy headers. Only the final header block matters.
    let (headers, body) = payload
        .rsplit_once("\r\n\r\n")
        .or_else(|| payload.rsplit_once("\n\n"))
        .ok_or("Decision response had no HTTP headers")?;
    let retry_after = headers
        .lines()
        .rev()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("retry-after")
                .then(|| value.trim().parse::<u64>().ok())
                .flatten()
        })
        .map(|seconds| Duration::from_secs(seconds.clamp(1, 120)));
    Ok(Response {
        status,
        body,
        retry_after,
    })
}

/// Fixed-endpoint Decisions API transport; credentials and payload never reach argv.
pub(crate) fn send_with(endpoint: &str, key: &str, request: &Value) -> Result<Value, String> {
    {
        let mut circuit = CIRCUIT.lock().unwrap_or_else(|p| p.into_inner());
        circuit.before()?;
    }
    let config = format!(
        "url = \"{endpoint}\"\nheader = \"Authorization: Bearer {}\"\n\
         header = \"Content-Type: application/json\"\n\
         data-binary = {}\n",
        key,
        quote(&request.to_string()),
    );
    let wire = match transport(&config) {
        Ok(wire) => wire,
        Err(kind) => match kind {
            NetworkFailure::Offline | NetworkFailure::Timeout => {
                CIRCUIT
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .failed(None);
                return Err(
                    "Remote choice is offline or timed out; exact commands still work.".into(),
                );
            }
            NetworkFailure::Other => {
                return Err("Decision request failed; no action was run.".into());
            }
        },
    };
    let reply = response(&wire)?;
    match reply.status {
        200 => {
            CIRCUIT.lock().unwrap_or_else(|p| p.into_inner()).success();
            serde_json::from_str(reply.body).map_err(|_| "Decision response was not JSON".into())
        }
        429 => {
            CIRCUIT
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .failed(Some(reply.retry_after.unwrap_or(Duration::from_secs(40))));
            Err(
                "Remote choice is rate limited. Exact local commands still work; nothing was run."
                    .into(),
            )
        }
        401 | 403 => {
            Err("Decision provider denied authentication or access. No action was run.".into())
        }
        500..=599 => Err("Decision provider is unavailable. No fallback was called.".into()),
        other => Err(format!(
            "Decision provider returned HTTP {other}. No fallback model was called."
        )),
    }
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn request(utterance: &str, plans: &[Vec<Action>]) -> Value {
    let mut criteria = BTreeMap::new();
    for (i, actions) in plans.iter().enumerate() {
        let ordered = actions
            .iter()
            .enumerate()
            .map(|(step, action)| {
                format!(
                    "{}. [{}] {}",
                    step + 1,
                    action.capability().id,
                    action.describe()
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        criteria.insert(
            format!("a{i}"),
            format!(
                "The speaker wants this COMPLETE ordered plan: {ordered}. Every clause \
                 of the utterance must be represented, in order. Do not choose this merely \
                 because an app or action is mentioned, or if any clause is unsupported."
            ),
        );
    }
    criteria.insert(
        "dictation".to_string(),
        "The speaker is speaking ordinary text, a note, or a question rather than \
         instructing X to carry out one of the complete available plans."
            .into(),
    );
    criteria.insert(
        "unsupported".to_string(),
        "Any part of the utterance requests something not represented by a COMPLETE \
         available plan, including unsupported actions, conditions, unresolved result \
         references, arbitrary shell commands, or extra steps. Never choose a partial plan."
            .into(),
    );
    json!({
        "model": crate::decider::Model::Flash.id(),
        "state": { "utterance": utterance },
        "questions": {
            "route": {
                "type": "choice",
                "instructions": "Choose the ONE COMPLETE ordered plan matching the ENTIRE \
                utterance, or dictation/unsupported. Reject a plan that drops, adds, or \
                changes any requested step. These proposals are not authority to execute.",
                "criteria": criteria,
            },
            "is_command": {
                "type": "noul",
                "instructions": "Is the speaker explicitly instructing a desktop assistant \
                 to perform the ENTIRE offered plan now, with every clause a command \
                 rather than dictation, a condition, a question, or an unsupported request?",
                "criteria": {
                    "true": "An explicit instruction to perform every step of a complete supported plan now",
                    "false": "Any plain dictation, question, condition, or unsupported goal in the utterance",
                },
            },
        },
    })
}

fn known_label(label: &str, count: usize) -> bool {
    matches!(label, "dictation" | "unsupported")
        || label
            .strip_prefix('a')
            .and_then(|number| number.parse::<usize>().ok())
            .is_some_and(|index| index < count && label == format!("a{index}"))
}

fn select(answer: &Value, plans: &[Vec<Action>], smart: bool) -> Result<Reply, String> {
    let route = answer
        .pointer("/answers/route")
        .ok_or("The decision model supplied no route decision")?;
    let label = route
        .get("choice")
        .and_then(Value::as_str)
        .ok_or("The decision model supplied no route label")?;
    if !known_label(label, plans.len()) {
        return Err("The decision model returned a plan label that was never offered".into());
    }
    let probabilities = route
        .get("probabilities")
        .and_then(Value::as_object)
        .ok_or("The decision model supplied no choice probabilities")?;
    for (name, probability) in probabilities {
        if !known_label(name, plans.len())
            || probability
                .as_f64()
                .is_none_or(|p| !p.is_finite() || !(0.0..=1.0).contains(&p))
        {
            return Err("The decision model returned an invalid plan probability entry".into());
        }
    }
    let confidence = probabilities
        .get(label)
        .and_then(Value::as_f64)
        .ok_or("The decision model returned an invalid choice probability")?;
    let runner_up = probabilities
        .iter()
        .filter(|(name, _)| name.as_str() != label)
        .filter_map(|(_, v)| v.as_f64())
        .fold(0.0_f64, f64::max);
    let intent = answer
        .pointer("/answers/is_command/noul")
        .and_then(Value::as_f64)
        .filter(|p| p.is_finite() && (0.0..=1.0).contains(p))
        .ok_or("The decision model supplied no valid command probability")?;

    if label == "dictation" && smart {
        return Ok(Reply::Dictation);
    }
    if label == "unsupported" || label == "dictation" {
        return Err(
            "The decision model did not find a supported X command. Nothing was run.".into(),
        );
    }

    if confidence < MIN_CONFIDENCE || confidence - runner_up < MIN_MARGIN || intent < MIN_INTENT {
        return if smart {
            Ok(Reply::Dictation)
        } else {
            Err(
                "The decision model was unsure which complete plan you meant. Nothing was run."
                    .into(),
            )
        };
    }
    let i = label
        .strip_prefix('a')
        .and_then(|s| s.parse::<usize>().ok())
        .ok_or("The decision model returned an unrecognized action label")?;
    let actions = plans
        .get(i)
        .filter(|actions| !actions.is_empty())
        .ok_or("The decision model returned a plan that was never offered")?
        .clone()
        .into_iter()
        .map(Action::validate)
        .collect::<Result<Vec<_>, _>>()?;
    tools::validate_sequence(&actions)?;
    Ok(Reply::Steps(actions))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod compound_tests;

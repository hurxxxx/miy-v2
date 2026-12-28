//! One renderer for command results; protocol streams keep their own stdout.
use crate::cli_error;
use clap::ValueEnum;
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Write};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum OutputMode {
    #[default]
    Auto,
    Text,
    Json,
    Jsonl,
}

impl OutputMode {
    pub fn resolve(self, is_terminal: bool) -> Self {
        match self {
            Self::Auto if is_terminal => Self::Text,
            Self::Auto => Self::Json,
            explicit => explicit,
        }
    }
}

#[derive(Debug)]
pub enum Outcome {
    Data(Value),
    Raw,
}

// A dry-run can fill several terminal screens. Put any required downgrade
// decision before the detailed fields, without changing machine output.
fn downgrade_notice(value: &Value) -> Option<String> {
    let change = value.pointer("/releaseImpact/versionDowngrade")?;
    let environment = if value
        .pointer("/input/target/environment")
        .and_then(Value::as_str)
        == Some("prod")
    {
        crate::runtime_contract::Environment::Prod
    } else {
        crate::runtime_contract::Environment::Dev
    };
    let (current, requested) = crate::cli_remote::downgrade_versions(change, environment)?;
    Some(format!(
        "WARNING — {environment} version downgrade from {current} to {requested}. Review the saved plan and use --if-current. --yes alone cannot authorize this change. The database is not rolled back."
    ))
}

pub(crate) fn running_notice(environment: crate::runtime_contract::Environment) -> &'static str {
    match environment {
        crate::runtime_contract::Environment::Prod => {
            "This exact release is already running in prod. Promoting it again stops and replaces the running app without changing the version. Skip this step unless you intend to redeploy."
        }
        crate::runtime_contract::Environment::Dev => {
            "This build is already running in dev. Deploying it again stops and replaces the running app. Skip this step unless you intend to redeploy."
        }
    }
}

fn plan_notice(value: &Value) -> Option<String> {
    if value["canSubmit"] == false
        && let Some(message) = value
            .get("checks")
            .and_then(Value::as_array)
            .and_then(|checks| {
                crate::runtime_contract::primary_guidance(
                    checks
                        .iter()
                        .filter(|check| check["status"] == "failed")
                        .filter_map(|check| {
                            Some((
                                check["name"].as_str()?.parse().ok()?,
                                check["code"].as_str()?.parse().ok()?,
                            ))
                        }),
                )
            })
    {
        return Some(format!("Cannot submit. {message}"));
    }
    if value["canSubmit"] == true
        && value.pointer("/releaseImpact/alreadyRunning") == Some(&Value::Bool(true))
        && let Some(environment) = value
            .pointer("/input/target/environment")
            .and_then(Value::as_str)
            .and_then(|v| v.parse().ok())
    {
        return Some(format!("WARNING — {}", running_notice(environment)));
    }
    downgrade_notice(value)
}

fn text_value(writer: &mut impl Write, value: &Value, indent: usize) -> io::Result<()> {
    let padding = " ".repeat(indent);
    match value {
        Value::Object(fields) if !fields.is_empty() => {
            for (key, value) in fields {
                if value.is_object() || value.is_array() {
                    writeln!(writer, "{padding}{key}:")?;
                    text_value(writer, value, indent + 2)?;
                } else {
                    write!(writer, "{padding}{key}: ")?;
                    text_scalar(writer, value, indent + 2)?;
                }
            }
        }
        Value::Array(items) if !items.is_empty() => {
            for item in items {
                if item.is_object() || item.is_array() {
                    writeln!(writer, "{padding}-")?;
                    text_value(writer, item, indent + 2)?;
                } else {
                    write!(writer, "{padding}- ")?;
                    text_scalar(writer, item, indent + 2)?;
                }
            }
        }
        _ => {
            write!(writer, "{padding}")?;
            text_scalar(writer, value, indent)?;
        }
    }
    Ok(())
}

fn text_scalar(writer: &mut impl Write, value: &Value, indent: usize) -> io::Result<()> {
    if let Some(text) = value.as_str() {
        for (index, line) in text.split('\n').enumerate() {
            if index != 0 {
                write!(writer, "{}", " ".repeat(indent))?;
            }
            writeln!(writer, "{line}")?;
        }
        Ok(())
    } else {
        writeln!(writer, "{value}")
    }
}

fn json_line(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    writer.write_all(&bytes)?;
    writer.write_all(b"\n")
}

#[derive(Default)]
struct OutputContext<'a> {
    server: Option<(String, String)>,
    notice: Option<&'a crate::cli_update::Notice>,
}

fn metadata(data: &Value, context: &OutputContext<'_>) -> Value {
    let mut meta = serde_json::Map::new();
    if let Some((name, origin)) = &context.server {
        meta.insert("context".into(), json!(name));
        meta.insert("origin".into(), json!(origin));
    }
    if let Some(notice) = context.notice {
        meta.insert("cliVersionNotice".into(), json!(notice));
    }
    if let Some(cursor) = data.get("nextCursor") {
        meta.insert("nextCursor".into(), cursor.clone());
    }
    Value::Object(meta)
}

fn emit_to(
    mode: OutputMode,
    command: &str,
    result: &Result<Outcome, anyhow::Error>,
    raw: bool,
    context: &OutputContext<'_>,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> io::Result<i32> {
    match result {
        Ok(Outcome::Raw) => Ok(0),
        Ok(Outcome::Data(data)) => {
            let meta = metadata(data, context);
            let notice = if mode == OutputMode::Text
                && matches!(command, "app deploy" | "app promote" | "job retry")
            {
                plan_notice(data)
            } else {
                None
            };
            let projected;
            let data = if let Some(fields) = crate::cli_config::options().fields.as_deref() {
                match crate::cli_input::project(data, fields) {
                    Ok(value) => {
                        projected = value;
                        &projected
                    }
                    Err(error) => {
                        return emit_to(mode, command, &Err(error), raw, context, stdout, stderr);
                    }
                }
            } else {
                data
            };
            if mode == OutputMode::Text {
                if let Some(notice) = notice {
                    writeln!(stdout, "{notice}")?;
                }
                text_value(stdout, data, 0)?;
            } else {
                json_line(
                    stdout,
                    &json!({
                        "schemaVersion":1,"command":command,"ok":true,
                        "data":data,"error":null,"meta":meta
                    }),
                )?;
            }
            Ok(0)
        }
        Err(error) => {
            let failure = cli_error::classify(error);
            if raw || mode == OutputMode::Text {
                writeln!(stderr, "error[{}]: {}", failure.code, failure.message)?;
            } else {
                json_line(
                    stdout,
                    &json!({
                        "schemaVersion":1,"command":command,"ok":false,
                        "data":null,"error":failure,"meta":context.notice.map_or_else(|| json!({}), |n| json!({"cliVersionNotice":n}))
                    }),
                )?;
            }
            Ok(failure.exit())
        }
    }
}

pub fn emit(
    mode: OutputMode,
    command: &str,
    result: &Result<Outcome, anyhow::Error>,
    raw: bool,
    notice: Option<&crate::cli_update::Notice>,
) -> io::Result<i32> {
    let stdout = io::stdout();
    let mode = mode.resolve(stdout.is_terminal());
    let server = match result {
        Ok(Outcome::Data(_)) if mode != OutputMode::Text => crate::cli_config::selected()
            .ok()
            .map(|(name, context)| (name, context.origin)),
        _ => None,
    };
    emit_to(
        mode,
        command,
        result,
        raw,
        &OutputContext { server, notice },
        &mut stdout.lock(),
        &mut io::stderr().lock(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_error::{Category, CliError};

    fn rendered(
        mode: OutputMode,
        result: Result<Outcome, anyhow::Error>,
        raw: bool,
    ) -> (i32, Vec<u8>, Vec<u8>) {
        let mut stdout = vec![];
        let mut stderr = vec![];
        let code = emit_to(
            mode,
            "app status",
            &result,
            raw,
            &OutputContext::default(),
            &mut stdout,
            &mut stderr,
        )
        .unwrap();
        (code, stdout, stderr)
    }

    #[test]
    fn selected_server_and_pagination_are_explicit_output_metadata() {
        let context = OutputContext {
            server: Some(("example".into(), "https://portal.example".into())),
            notice: None,
        };
        assert_eq!(
            metadata(&json!({"nextCursor":"more"}), &context),
            json!({"context":"example","origin":"https://portal.example","nextCursor":"more"})
        );
    }

    #[test]
    fn auto_depends_only_on_stdout_tty_and_explicit_modes_are_preserved() {
        assert_eq!(OutputMode::Auto.resolve(true), OutputMode::Text);
        assert_eq!(OutputMode::Auto.resolve(false), OutputMode::Json);
        for mode in [OutputMode::Text, OutputMode::Json, OutputMode::Jsonl] {
            assert_eq!(mode.resolve(true), mode);
            assert_eq!(mode.resolve(false), mode);
        }
    }

    #[test]
    fn dev_downgrade_notice_precedes_the_plan_in_text_only() {
        let value =
            json!({"releaseImpact":{"versionDowngrade":{"current":"1.10.0","requested":"1.9.0"}}});
        for mode in [OutputMode::Text, OutputMode::Json] {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let code = emit_to(
                mode,
                "app deploy",
                &Ok(Outcome::Data(value.clone())),
                false,
                &OutputContext::default(),
                &mut stdout,
                &mut stderr,
            )
            .unwrap();
            assert_eq!(code, 0);
            assert!(stderr.is_empty());
            if mode == OutputMode::Text {
                let text = String::from_utf8(stdout).unwrap();
                assert!(text.starts_with("WARNING — dev version downgrade from 1.10.0 to 1.9.0."));
                assert!(text.contains("versionDowngrade"));
            } else {
                assert_eq!(
                    serde_json::from_slice::<Value>(&stdout).unwrap()["data"],
                    value
                );
            }
        }
        let legacy = json!({"releaseImpact":{"versionDowngrade":{"current":"01.010.0","requested":"1.9.0"}}});
        assert!(
            downgrade_notice(&legacy)
                .unwrap()
                .contains("01.010.0 to 1.9.0")
        );
        for requested in ["1.10.0", "1.12.0", "1.0.0\ninvalid", "01.9.0"] {
            assert!(downgrade_notice(&json!({"releaseImpact":{"versionDowngrade":{"current":"1.10.0","requested":requested}}})).is_none());
        }
    }

    #[test]
    fn running_release_notice_does_not_mistake_a_return_for_a_repeat() {
        let mut plan = json!({"input":{"target":{"environment":"prod"}},"canSubmit":true,"releaseImpact":{"ranInProduction":true}});
        assert!(plan_notice(&plan).is_none());
        plan["releaseImpact"]["alreadyRunning"] = json!(true);
        assert!(
            plan_notice(&plan)
                .unwrap()
                .contains("already running in prod")
        );
        plan["input"]["target"]["environment"] = json!("dev");
        assert!(
            plan_notice(&plan)
                .unwrap()
                .contains("already running in dev")
        );
        plan["canSubmit"] = json!(false);
        assert!(plan_notice(&plan).is_none());
    }

    #[test]
    fn production_downgrade_and_official_refusal_identify_the_required_action() {
        let mut plan = json!({"input":{"target":{"environment":"prod"}},"releaseImpact":{"versionDowngrade":{"current":"1.10.0","requested":"01.9.0"}}});
        let notice = plan_notice(&plan).unwrap();
        assert!(notice.contains("prod version downgrade from 1.10.0 to 01.9.0"));
        assert!(notice.contains("--if-current"));
        plan["input"]["target"]["environment"] = json!("dev");
        assert!(plan_notice(&plan).is_none());
        let rejected = json!({"canSubmit":false,"checks":[{"name":"officialRelease","status":"failed","code":"official_release_required","reason":"arbitrary text"}]});
        let notice = plan_notice(&rejected).unwrap();
        assert!(notice.contains("miy app build") && !notice.contains("arbitrary text"));
        let mut denied = json!({"canSubmit":false,"checks":[{"name":"releaseAcceptance","status":"failed","code":"release_not_accepted","reason":"untrusted explanation"}]});
        let notice = plan_notice(&denied).unwrap();
        assert!(notice.contains("release ID") && !notice.contains("untrusted explanation"));
        let mut both = denied.clone();
        both["checks"].as_array_mut().unwrap().insert(
            0,
            json!({"name":"releaseImpact","status":"failed","code":"release_impact_blocked"}),
        );
        assert_eq!(plan_notice(&both).as_deref(), Some(notice.as_str()));
        both["checks"].as_array_mut().unwrap().reverse();
        assert_eq!(plan_notice(&both).as_deref(), Some(notice.as_str()));
        denied["checks"][0]["name"] = json!("image");
        assert!(plan_notice(&denied).is_none());
    }

    #[test]
    fn json_success_is_one_utf8_envelope_with_empty_stderr() {
        let (code, stdout, stderr) = rendered(
            OutputMode::Json,
            Ok(Outcome::Data(
                json!({"name":"한글 앱","value":"line one\nline two"}),
            )),
            false,
        );
        assert_eq!(code, 0);
        assert!(stderr.is_empty());
        let text = std::str::from_utf8(&stdout).unwrap();
        assert!(text.contains("한글 앱"));
        assert_eq!(text.lines().count(), 1);
        assert_eq!(
            serde_json::from_slice::<Value>(&stdout).unwrap(),
            json!({
                "schemaVersion":1,"command":"app status","ok":true,
                "data":{"name":"한글 앱","value":"line one\nline two"},"error":null,"meta":{}
            })
        );
    }

    #[test]
    fn json_failure_is_on_stdout_and_returns_the_typed_exit_code() {
        let (code, stdout, stderr) = rendered(
            OutputMode::Json,
            Err(CliError::new(Category::Auth, "login_required", "Sign in to continue.").into()),
            false,
        );
        assert_eq!(code, 3);
        assert!(stderr.is_empty());
        let value: Value = serde_json::from_slice(&stdout).unwrap();
        assert_eq!(value["schemaVersion"], 1);
        assert_eq!(value["ok"], false);
        assert!(value["data"].is_null());
        assert_eq!(value["error"]["code"], "login_required");
        assert_eq!(value["error"]["retryable"], false);
        assert_eq!(value["meta"], json!({}));
        assert_eq!(std::str::from_utf8(&stdout).unwrap().lines().count(), 1);
    }

    #[test]
    fn protocol_streams_never_receive_an_envelope() {
        let (code, stdout, stderr) = rendered(OutputMode::Json, Ok(Outcome::Raw), true);
        assert_eq!(code, 0);
        assert!(stdout.is_empty());
        assert!(stderr.is_empty());
        let (code, stdout, stderr) = rendered(
            OutputMode::Json,
            Err(anyhow::anyhow!("secret-token-from-protocol-error")),
            true,
        );
        assert_eq!(code, 1);
        assert!(stdout.is_empty());
        let stderr = std::str::from_utf8(&stderr).unwrap();
        assert!(stderr.starts_with("error[internal_error]:"));
        assert!(!stderr.contains("secret-token"));
    }

    #[test]
    fn text_renders_labeled_nested_data_and_errors_go_to_stderr() {
        let (code, stdout, stderr) = rendered(
            OutputMode::Text,
            Ok(Outcome::Data(
                json!({"name":"한글 앱","health":{"status":"ready"},"checks":["one","two"]}),
            )),
            false,
        );
        assert_eq!(code, 0);
        assert!(stderr.is_empty());
        let text = std::str::from_utf8(&stdout).unwrap();
        assert!(text.contains("name: 한글 앱\n"));
        assert!(text.contains("health:\n  status: ready\n"));
        assert!(text.contains("checks:\n  - one\n  - two\n"));
        let (code, stdout, stderr) = rendered(
            OutputMode::Text,
            Err(CliError::new(Category::Interrupted, "interrupted", "Observation stopped.").into()),
            false,
        );
        assert_eq!(code, 130);
        assert!(stdout.is_empty());
        assert!(
            std::str::from_utf8(&stderr)
                .unwrap()
                .contains("Observation stopped.")
        );
    }

    #[test]
    fn output_write_failures_are_returned() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let error = emit_to(
            OutputMode::Json,
            "app status",
            &Ok(Outcome::Data(json!({}))),
            false,
            &OutputContext::default(),
            &mut Closed,
            &mut vec![],
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    }
}

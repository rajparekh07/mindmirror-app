//! Session settings (ACP session config options): what `session/new` and `session/load` offer,
//! `set_option`, and the agent's own `config_option_update`s, against an in-process fake agent
//! shaped like claude-agent-acp: a model, an effort whose values depend on the model, a mode in
//! groups, and a boolean toggle mindmirror leaves out.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema as acp;
use agent_client_protocol::{Agent, Client, ConnectTo};
use mm_acp::*;

#[derive(Default)]
struct Fake {
    /// Model and effort, by session.
    picks: Mutex<std::collections::HashMap<String, (String, String)>>,
    /// Every set the client sent: session, option, value.
    sets: Mutex<Vec<(String, String, String)>>,
}

fn efforts(model: &str) -> Vec<&'static str> {
    match model {
        "haiku" => vec![],
        "opus" => vec!["low", "medium", "high", "max"],
        _ => vec!["low", "medium", "high"],
    }
}

fn config(model: &str, effort: &str) -> Vec<acp::SessionConfigOption> {
    let mut out = vec![
        acp::SessionConfigOption::select(
            "model",
            "Model",
            model.to_owned(),
            vec![
                acp::SessionConfigSelectOption::new("sonnet", "Sonnet"),
                acp::SessionConfigSelectOption::new("opus", "Opus").description("Most capable"),
                acp::SessionConfigSelectOption::new("haiku", "Haiku"),
            ],
        )
        .category(acp::SessionConfigOptionCategory::Model),
    ];
    let levels = efforts(model);
    if !levels.is_empty() {
        out.push(
            // No category: known by its id, as Codex's `reasoning_effort` would be.
            acp::SessionConfigOption::select(
                "reasoning_effort",
                "Effort",
                effort.to_owned(),
                levels
                    .iter()
                    .map(|l| acp::SessionConfigSelectOption::new(*l, l.to_uppercase()))
                    .collect::<Vec<_>>(),
            ),
        );
    }
    out.push(
        acp::SessionConfigOption::select(
            "mode",
            "Mode",
            "default",
            vec![
                acp::SessionConfigSelectGroup::new(
                    "safe",
                    "Safe",
                    vec![acp::SessionConfigSelectOption::new("default", "Ask")],
                ),
                acp::SessionConfigSelectGroup::new(
                    "bold",
                    "Bold",
                    vec![acp::SessionConfigSelectOption::new("auto", "Auto")],
                ),
            ],
        )
        .category(acp::SessionConfigOptionCategory::Mode),
    );
    out.push(acp::SessionConfigOption::boolean("fast", "Fast", false));
    out
}

fn fake_agent(state: Arc<Fake>) -> impl ConnectTo<Client> + 'static {
    let (new_state, load_state, set_state, prompt_state) =
        (state.clone(), state.clone(), state.clone(), state);
    Agent
        .v1()
        .name("options-agent")
        .on_receive_request(
            async move |_req: acp::InitializeRequest, responder, _cx| {
                responder.respond(
                    acp::InitializeResponse::new(ProtocolVersion::V1)
                        .agent_capabilities(acp::AgentCapabilities::new().load_session(true)),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: acp::NewSessionRequest, responder, _cx| {
                let mut picks = new_state.picks.lock().unwrap();
                let id = format!("s{}", picks.len() + 1);
                picks.insert(id.clone(), ("sonnet".into(), "medium".into()));
                responder.respond(
                    acp::NewSessionResponse::new(id).config_options(config("sonnet", "medium")),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::LoadSessionRequest, responder, _cx| {
                load_state
                    .picks
                    .lock()
                    .unwrap()
                    .insert(req.session_id.0.to_string(), ("opus".into(), "max".into()));
                responder
                    .respond(acp::LoadSessionResponse::new().config_options(config("opus", "max")))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::SetSessionConfigOptionRequest, responder, _cx| {
                let sid = req.session_id.0.to_string();
                let value = req
                    .value
                    .as_value_id()
                    .map(|v| v.0.to_string())
                    .unwrap_or_default();
                set_state.sets.lock().unwrap().push((
                    sid.clone(),
                    req.config_id.0.to_string(),
                    value.clone(),
                ));
                let mut picks = set_state.picks.lock().unwrap();
                let Some((model, effort)) = picks.get_mut(&sid) else {
                    return responder
                        .respond_with_error(agent_client_protocol::Error::invalid_params());
                };
                match req.config_id.0.as_ref() {
                    "model" => {
                        *model = value;
                        // A model without the effort keeps the nearest it has.
                        let levels = efforts(model);
                        if !levels.contains(&effort.as_str()) {
                            *effort = levels.last().map(|l| l.to_string()).unwrap_or_default();
                        }
                    }
                    "reasoning_effort" => *effort = value,
                    // An answer that lists nothing, as a confused agent might send.
                    "mode" => {
                        return responder.respond(acp::SetSessionConfigOptionResponse::new(vec![]));
                    }
                    _ => {
                        return responder
                            .respond_with_error(agent_client_protocol::Error::invalid_params());
                    }
                }
                responder.respond(acp::SetSessionConfigOptionResponse::new(config(
                    model, effort,
                )))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::PromptRequest, responder, cx| {
                // A subagent's session reports its own settings: not one the client opened.
                cx.send_notification(acp::SessionNotification::new(
                    acp::SessionId::new("subagent-1"),
                    acp::SessionUpdate::ConfigOptionUpdate(acp::ConfigOptionUpdate::new(config(
                        "opus", "max",
                    ))),
                ))?;
                // The agent changes its own model mid-turn (say, a fallback) and says so.
                let sid = req.session_id.clone();
                prompt_state
                    .picks
                    .lock()
                    .unwrap()
                    .insert(sid.0.to_string(), ("haiku".into(), String::new()));
                cx.send_notification(acp::SessionNotification::new(
                    sid,
                    acp::SessionUpdate::ConfigOptionUpdate(acp::ConfigOptionUpdate::new(config(
                        "haiku", "",
                    ))),
                ))?;
                responder.respond(acp::PromptResponse::new(acp::StopReason::EndTurn))
            },
            agent_client_protocol::on_receive_request!(),
        )
}

async fn start() -> (tempfile::TempDir, Arc<Fake>, AcpConnection, Events) {
    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(Fake::default());
    let (conn, events) = connect_to(fake_agent(state.clone()), ClientOptions::new(dir.path()))
        .await
        .expect("connect");
    (dir, state, conn, events)
}

fn current(options: &[SessionOption], kind: OptionKind) -> Option<String> {
    option_of(options, kind).map(|o| o.current.clone())
}

#[tokio::test]
async fn a_new_session_offers_its_model_and_effort() {
    let (_dir, _state, conn, _events) = start().await;
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let options = conn.options(&s);

    let model = option_of(&options, OptionKind::Model).expect("a model setting");
    assert_eq!(model.id, "model");
    assert_eq!(model.current, "sonnet");
    let names: Vec<_> = model.values.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Sonnet", "Opus", "Haiku"]);
    assert_eq!(model.values[1].description.as_deref(), Some("Most capable"));

    // No category, known by its id.
    let effort = option_of(&options, OptionKind::Effort).expect("an effort setting");
    assert_eq!(
        (effort.id.as_str(), effort.current.as_str()),
        ("reasoning_effort", "medium")
    );
    assert!(effort.offers("high") && !effort.offers("max"));

    // Grouped values are flattened; the boolean toggle is left out. The mode is known as one.
    let mode = options.iter().find(|o| o.id == "mode").expect("mode");
    assert_eq!(mode.kind, OptionKind::Mode);
    let ids: Vec<_> = mode.values.iter().map(|v| v.id.as_str()).collect();
    assert_eq!(ids, ["default", "auto"]);
    assert!(options.iter().all(|o| o.id != "fast"));

    // A session nobody opened has none.
    assert!(conn.options(&SessionId("nope".into())).is_empty());
}

#[tokio::test]
async fn setting_the_model_brings_back_its_efforts() {
    let (_dir, state, conn, _events) = start().await;
    let s = conn.new_session(NewSession::default()).await.unwrap();

    let after = conn.set_option(s.clone(), "model", "opus").await.unwrap();
    assert_eq!(current(&after, OptionKind::Model).as_deref(), Some("opus"));
    let effort = option_of(&after, OptionKind::Effort).unwrap();
    assert!(effort.offers("max"), "Opus's own efforts");
    assert_eq!(conn.options(&s), after, "kept for the session");

    let after = conn
        .set_option(s.clone(), "reasoning_effort", "max")
        .await
        .unwrap();
    assert_eq!(current(&after, OptionKind::Effort).as_deref(), Some("max"));

    // A model with no effort setting at all.
    let after = conn.set_option(s.clone(), "model", "haiku").await.unwrap();
    assert!(option_of(&after, OptionKind::Effort).is_none());

    assert_eq!(
        *state.sets.lock().unwrap(),
        [
            ("s1".into(), "model".into(), "opus".into()),
            ("s1".into(), "reasoning_effort".into(), "max".into()),
            ("s1".into(), "model".into(), "haiku".into()),
        ]
    );
}

#[tokio::test]
async fn values_the_agent_didnt_offer_are_refused_without_asking_it() {
    let (_dir, state, conn, _events) = start().await;
    let s = conn.new_session(NewSession::default()).await.unwrap();

    let e = conn
        .set_option(s.clone(), "model", "gpt-9")
        .await
        .unwrap_err();
    assert!(e.to_string().contains("Model has no value “gpt-9”"), "{e}");
    let e = conn
        .set_option(s.clone(), "temperature", "1")
        .await
        .unwrap_err();
    assert!(
        e.to_string().contains("no setting called “temperature”"),
        "{e}"
    );
    // Sonnet has no max effort.
    assert!(
        conn.set_option(s.clone(), "reasoning_effort", "max")
            .await
            .is_err()
    );
    let e = conn
        .set_option(SessionId("nope".into()), "model", "opus")
        .await
        .unwrap_err();
    assert!(e.to_string().contains("no setting"), "{e}");

    assert!(
        state.sets.lock().unwrap().is_empty(),
        "nothing reached the agent"
    );
    assert_eq!(
        current(&conn.options(&s), OptionKind::Model).as_deref(),
        Some("sonnet")
    );
}

#[tokio::test]
async fn the_agents_own_changes_are_streamed_and_kept() {
    let (_dir, _state, conn, mut events) = start().await;
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let stop = tokio::time::timeout(
        Duration::from_secs(5),
        conn.prompt(s.clone(), vec!["hi".into()]),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(stop, StopReason::EndTurn);

    let mut streamed = None;
    while let Ok(ev) = events.try_recv() {
        if let Event::Update {
            session,
            update: Update::Options(o),
        } = ev
            && session == s
        {
            streamed = Some(o);
        }
    }
    let streamed = streamed.expect("a config_option_update");
    // The subagent's session isn't kept: only sessions this connection opened.
    assert!(conn.options(&SessionId("subagent-1".into())).is_empty());
    assert_eq!(
        current(&streamed, OptionKind::Model).as_deref(),
        Some("haiku")
    );
    assert_eq!(conn.options(&s), streamed);
}

#[tokio::test]
async fn a_loaded_session_offers_its_own_settings() {
    let (_dir, _state, conn, _events) = start().await;
    conn.load_session(SessionId("earlier".into()), NewSession::default())
        .await
        .unwrap();
    let options = conn.options(&SessionId("earlier".into()));
    assert_eq!(
        current(&options, OptionKind::Model).as_deref(),
        Some("opus")
    );
    assert_eq!(
        current(&options, OptionKind::Effort).as_deref(),
        Some("max")
    );
}

#[tokio::test]
async fn an_answer_that_lists_nothing_keeps_what_was_known() {
    let (_dir, _state, conn, _events) = start().await;
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let after = conn.set_option(s.clone(), "mode", "auto").await.unwrap();
    assert_eq!(after.len(), 3, "model, effort and mode are still known");
    let mode = after.iter().find(|o| o.id == "mode").unwrap();
    assert_eq!(mode.current, "auto");
    assert_eq!(
        current(&after, OptionKind::Model).as_deref(),
        Some("sonnet")
    );
    assert_eq!(conn.options(&s), after);
}

/// An agent whose `session/new` offers `options`, as sent.
fn sends(options: Vec<acp::SessionConfigOption>) -> impl ConnectTo<Client> + 'static {
    Agent
        .v1()
        .name("big-agent")
        .on_receive_request(
            async move |_req: acp::InitializeRequest, responder, _cx| {
                responder.respond(acp::InitializeResponse::new(ProtocolVersion::V1))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: acp::NewSessionRequest, responder, _cx| {
                responder
                    .respond(acp::NewSessionResponse::new("s1").config_options(options.clone()))
            },
            agent_client_protocol::on_receive_request!(),
        )
}

#[tokio::test]
async fn what_an_agent_sends_is_capped() {
    use mm_acp::v1::{MAX_DESCRIPTION, MAX_NAME, MAX_OPTIONS, MAX_VALUES};
    let long = "x".repeat(1_000_000);
    let mut options = vec![
        // 5,000 values, a huge name and description, and a value whose id is too long to keep.
        acp::SessionConfigOption::select(
            "model",
            long.clone(),
            "m0",
            std::iter::once(acp::SessionConfigSelectOption::new(
                long.clone(),
                "too long",
            ))
            .chain((0..5_000).map(|i| {
                acp::SessionConfigSelectOption::new(format!("m{i}"), long[..600].to_owned())
                    .description(long[..600].to_owned())
            }))
            .collect::<Vec<_>>(),
        )
        .description(long.clone())
        .category(acp::SessionConfigOptionCategory::Model),
        // An id too long to send back: the whole setting goes.
        acp::SessionConfigOption::select(
            long.clone(),
            "Effort",
            "low",
            vec![acp::SessionConfigSelectOption::new("low", "Low")],
        )
        .category(acp::SessionConfigOptionCategory::ThoughtLevel),
        // A current value too long to keep.
        acp::SessionConfigOption::select(
            "speed",
            "Speed",
            long.clone(),
            vec![acp::SessionConfigSelectOption::new("fast", "Fast")],
        ),
    ];
    // Far more settings than are kept.
    options.extend((0..100).map(|i| {
        acp::SessionConfigOption::select(
            format!("extra{i}"),
            "Extra",
            "a",
            vec![acp::SessionConfigSelectOption::new("a", "A")],
        )
    }));
    let dir = tempfile::tempdir().unwrap();
    let (conn, _events) = connect_to(sends(options), ClientOptions::new(dir.path()))
        .await
        .unwrap();
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let got = conn.options(&s);

    assert_eq!(got.len(), MAX_OPTIONS);
    let model = &got[0];
    assert_eq!(model.id, "model");
    assert_eq!(model.name.chars().count(), MAX_NAME);
    assert_eq!(
        model.description.as_ref().unwrap().chars().count(),
        MAX_DESCRIPTION
    );
    assert_eq!(model.values.len(), MAX_VALUES);
    assert_eq!(
        model.values[0].id, "m0",
        "the too-long id was dropped, not cut"
    );
    assert!(
        model
            .values
            .iter()
            .all(|v| v.name.chars().count() <= MAX_NAME)
    );
    assert!(model.values.iter().all(|v| {
        v.description
            .as_ref()
            .is_some_and(|d| d.chars().count() <= MAX_DESCRIPTION)
    }));
    assert!(
        option_of(&got, OptionKind::Effort).is_none(),
        "its id was too long"
    );
    assert!(
        got.iter().all(|o| o.id != "speed"),
        "its current value was too long"
    );
    assert_eq!(got[1].id, "extra0");
}

/// An agent that offers its modes only the older way: `modes` in `session/new`'s answer and
/// `session/set_mode`, which it records in `set`.
fn legacy(set: Arc<Mutex<Vec<String>>>) -> impl ConnectTo<Client> + 'static {
    Agent
        .v1()
        .name("legacy-agent")
        .on_receive_request(
            async move |_req: acp::InitializeRequest, responder, _cx| {
                responder.respond(acp::InitializeResponse::new(ProtocolVersion::V1))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: acp::NewSessionRequest, responder, _cx| {
                responder.respond(
                    acp::NewSessionResponse::new("s1")
                        .modes(acp::SessionModeState::new(
                            "bypassPermissions",
                            vec![
                                acp::SessionMode::new("default", "Manual"),
                                acp::SessionMode::new("bypassPermissions", "Bypass permissions"),
                            ],
                        ))
                        .config_options(vec![
                            acp::SessionConfigOption::select(
                                "model",
                                "Model",
                                "sonnet",
                                vec![
                                    acp::SessionConfigSelectOption::new("sonnet", "Sonnet"),
                                    acp::SessionConfigSelectOption::new("opus", "Opus"),
                                ],
                            )
                            .category(acp::SessionConfigOptionCategory::Model),
                        ]),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        // Answers a change with an empty list, as some agents do.
        .on_receive_request(
            async move |_req: acp::SetSessionConfigOptionRequest, responder, _cx| {
                responder.respond(acp::SetSessionConfigOptionResponse::new(vec![]))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::SetSessionModeRequest, responder, _cx| {
                set.lock().unwrap().push(req.mode_id.0.to_string());
                responder.respond(acp::SetSessionModeResponse::new())
            },
            agent_client_protocol::on_receive_request!(),
        )
}

#[tokio::test]
async fn older_session_modes_are_a_mode_setting_and_set_with_set_mode() {
    let dir = tempfile::tempdir().unwrap();
    let set = Arc::new(Mutex::new(Vec::new()));
    let (conn, _events) = connect_to(legacy(set.clone()), ClientOptions::new(dir.path()))
        .await
        .expect("connect");
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let options = conn.options(&s);
    let mode = option_of(&options, OptionKind::Mode).expect("a mode setting");
    assert_eq!(mode.id, LEGACY_MODE);
    assert_eq!(mode.current, "bypassPermissions");
    let names: Vec<_> = mode.values.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["Manual", "Bypass permissions"]);

    let after = conn
        .set_option(s.clone(), LEGACY_MODE, "default")
        .await
        .unwrap();
    assert_eq!(*set.lock().unwrap(), ["default"]);
    assert_eq!(
        current(&after, OptionKind::Mode).as_deref(),
        Some("default")
    );
    assert_eq!(conn.options(&s), after);
    // A mode it doesn't offer isn't sent.
    assert!(
        conn.set_option(s.clone(), LEGACY_MODE, "yolo")
            .await
            .is_err()
    );
    assert_eq!(set.lock().unwrap().len(), 1);
    // A model change answered with an empty list keeps the model and the mode.
    let after = conn.set_option(s.clone(), "model", "opus").await.unwrap();
    assert_eq!(current(&after, OptionKind::Model).as_deref(), Some("opus"));
    assert_eq!(
        current(&after, OptionKind::Mode).as_deref(),
        Some("default")
    );
    assert_eq!(after.len(), 2, "{after:?}");
}

#[tokio::test]
async fn close_session_is_refused_without_asking_an_agent_that_cant() {
    let dir = tempfile::tempdir().unwrap();
    let (conn, _events) = connect_to(sends(Vec::new()), ClientOptions::new(dir.path()))
        .await
        .unwrap();
    assert!(!conn.info().can_close_sessions);
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let closed = conn.close_session(s).await;
    assert!(matches!(closed, Err(Error::Agent(_))), "{closed:?}");
}

#[tokio::test]
async fn a_mode_is_kept_past_the_caps() {
    use mm_acp::v1::{MAX_NAME, MAX_OPTIONS};
    // Sixteen settings before the mode, and a current mode id too long to keep whole.
    let mut options: Vec<acp::SessionConfigOption> = (0..MAX_OPTIONS)
        .map(|i| {
            acp::SessionConfigOption::select(
                format!("o{i}"),
                "Other",
                "a",
                vec![acp::SessionConfigSelectOption::new("a", "A")],
            )
        })
        .collect();
    let long = "y".repeat(500);
    options.push(
        acp::SessionConfigOption::select(
            "mode",
            "Mode",
            long.clone(),
            vec![
                acp::SessionConfigSelectOption::new("default", "Manual"),
                acp::SessionConfigSelectOption::new(long, "Long"),
            ],
        )
        .category(acp::SessionConfigOptionCategory::Mode),
    );
    let dir = tempfile::tempdir().unwrap();
    let (conn, _events) = connect_to(sends(options), ClientOptions::new(dir.path()))
        .await
        .unwrap();
    let s = conn.new_session(NewSession::default()).await.unwrap();
    let kept = conn.options(&s);
    assert_eq!(kept.len(), MAX_OPTIONS);
    let mode = option_of(&kept, OptionKind::Mode).expect("the mode is kept");
    assert_eq!(
        mode.current.chars().count(),
        MAX_NAME + 1,
        "cut, not dropped"
    );
    assert!(mode.offers("default"));
}

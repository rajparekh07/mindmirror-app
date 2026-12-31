//! Signing in: an in-process fake agent that, like Codex's adapter, refuses `session/new` with
//! `auth_required` until the client calls `authenticate` with one of the methods it offered.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema as acp;
use agent_client_protocol::{Agent, Client, ConnectTo};
use mm_acp::*;

#[derive(Default)]
struct FakeState {
    signed_in: Mutex<bool>,
    /// Every `authenticate` the agent received, by method id.
    asked: Mutex<Vec<String>>,
}

fn fake_agent(state: Arc<FakeState>) -> impl ConnectTo<Client> + 'static {
    let auth_state = state.clone();
    let session_state = state;
    Agent
        .v1()
        .name("sign-in-agent")
        .on_receive_request(
            async move |_req: acp::InitializeRequest, responder, _cx| {
                responder.respond(
                    acp::InitializeResponse::new(ProtocolVersion::V1).auth_methods(vec![
                        acp::AuthMethod::Agent(
                            acp::AuthMethodAgent::new("chatgpt", "Log in with ChatGPT")
                                .description("Opens your browser".to_owned()),
                        ),
                        acp::AuthMethod::Agent(acp::AuthMethodAgent::new("broken", "Always fails")),
                        acp::AuthMethod::Terminal(
                            acp::AuthMethodTerminal::new("login", "Sign in in a terminal")
                                .args(vec!["login".into()])
                                .env(HashMap::from([("NO_COLOR".into(), "1".into())])),
                        ),
                    ]),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |req: acp::AuthenticateRequest, responder, _cx| {
                let id = req.method_id.0.to_string();
                auth_state.asked.lock().unwrap().push(id.clone());
                if id == "chatgpt" {
                    *auth_state.signed_in.lock().unwrap() = true;
                    responder.respond(acp::AuthenticateResponse::new())
                } else {
                    responder.respond_with_error(agent_client_protocol::Error::internal_error())
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_req: acp::NewSessionRequest, responder, _cx| {
                if *session_state.signed_in.lock().unwrap() {
                    responder.respond(acp::NewSessionResponse::new("s1"))
                } else {
                    responder.respond_with_error(agent_client_protocol::Error::auth_required())
                }
            },
            agent_client_protocol::on_receive_request!(),
        )
}

async fn start() -> (tempfile::TempDir, Arc<FakeState>, AcpConnection) {
    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(FakeState::default());
    let (conn, _events) = connect_to(fake_agent(state.clone()), ClientOptions::new(dir.path()))
        .await
        .expect("connect");
    (dir, state, conn)
}

#[tokio::test]
async fn initialize_lists_the_sign_in_methods_and_their_kinds() {
    let (_d, _state, conn) = start().await;
    let info = conn.info();
    assert_eq!(info.auth_methods, ["chatgpt", "broken", "login"]);
    assert_eq!(info.sign_in.len(), 3);
    assert_eq!(info.sign_in[0].name, "Log in with ChatGPT");
    assert_eq!(
        info.sign_in[0].description.as_deref(),
        Some("Opens your browser")
    );
    assert_eq!(info.sign_in[0].kind, SignInKind::Agent);
    assert_eq!(
        info.sign_in[2].kind,
        SignInKind::Terminal {
            args: vec!["login".into()],
            env: [("NO_COLOR".to_owned(), "1".to_owned())].into(),
        }
    );
}

#[tokio::test]
async fn a_session_needs_sign_in_until_authenticate_succeeds() {
    let (_d, state, conn) = start().await;
    let err = conn.new_session(NewSession::default()).await.unwrap_err();
    assert!(matches!(err, Error::AuthRequired(_)), "{err:?}");

    let err = conn.authenticate("broken").await.unwrap_err();
    assert!(matches!(err, Error::Agent(_)), "{err:?}");
    assert!(conn.new_session(NewSession::default()).await.is_err());

    conn.authenticate("chatgpt").await.expect("sign in");
    let s = conn
        .new_session(NewSession::default())
        .await
        .expect("session");
    assert_eq!(s.0, "s1");
    assert_eq!(*state.asked.lock().unwrap(), ["broken", "chatgpt"]);
}

#[tokio::test]
async fn methods_it_did_not_offer_or_that_run_in_a_terminal_never_reach_the_agent() {
    let (_d, state, conn) = start().await;
    for method in ["nope", "login", ""] {
        let err = conn.authenticate(method).await.unwrap_err();
        assert!(matches!(err, Error::Agent(_)), "{method}: {err:?}");
    }
    assert!(state.asked.lock().unwrap().is_empty());
}

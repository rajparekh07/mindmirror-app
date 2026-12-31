//! Tests of the settings themselves: reading and writing the JSON, agents, the default agent,
//! the user's slash commands and the preset pins.

use super::*;

fn claude() -> Agent {
    Agent::new(CLAUDE_CODE_ID, "Claude Code", "npx")
        .args(["-y", "@agentclientprotocol/claude-agent-acp@0.119.2"])
}

#[test]
fn access_is_full_unless_written_otherwise_and_unknown_values_ask() {
    let s = Settings::from_json(
        r#"{"version": 1, "agents": [
          {"id": "a", "name": "A", "command": "a"},
          {"id": "b", "name": "B", "command": "b", "access": "supervised"},
          {"id": "c", "name": "C", "command": "c", "access": "sometimes"},
          {"id": "d", "name": "D", "command": "d", "access": "full"}]}"#,
    )
    .unwrap();
    let access: Vec<Access> = s.agents.iter().map(|a| a.access).collect();
    assert_eq!(
        access,
        [
            Access::Full,
            Access::Supervised,
            Access::Supervised,
            Access::Full
        ],
        "an unknown value reads as the one that asks"
    );
    let text = s.to_json();
    assert_eq!(text.matches("\"access\"").count(), 2, "{text}");
    assert!(text.contains("\"access\": \"supervised\""), "{text}");
    assert_eq!(Access::from_id("supervised"), Some(Access::Supervised));
    assert_eq!(Access::from_id("x"), None);
}

#[test]
fn a_leading_tilde_is_the_home_folder() {
    let home = Some(std::path::Path::new("/Users/me"));
    assert_eq!(from_home("~/bin/agent", home), "/Users/me/bin/agent");
    for same in ["agent", "~", "~you/x", "a~/b", "--dir=~/x", "/x"] {
        assert_eq!(from_home(same, home), same);
    }
    assert_eq!(from_home("~/bin/agent", None), "~/bin/agent");
}

#[test]
fn first_run_has_claude_code_as_the_default() {
    let s = Settings::first_run(claude());
    assert_eq!(
        s.default_agent().map(|a| a.id.as_str()),
        Some(CLAUDE_CODE_ID)
    );
    assert_eq!(s.agents.len(), 1);
    assert_eq!(s.notes_folder, None);
}

#[test]
fn json_round_trips_and_keeps_unknown_fields() {
    let text = r#"{
      "version": 1,
      "theme": "sepia",
      "default_agent": "gemini",
      "agents": [
        {"id": "claude-code", "name": "Claude Code", "command": "npx",
         "args": ["-y", "@agentclientprotocol/claude-agent-acp@0.119.2"],
         "icon": "sparkle"},
        {"id": "gemini", "name": "Gemini CLI", "command": "gemini",
         "args": ["--experimental-acp"], "env": {"GEMINI_MODEL": "pro"}}
      ]
    }"#;
    let s = Settings::from_json(text).unwrap();
    assert_eq!(s.default_agent().unwrap().name, "Gemini CLI");
    assert_eq!(s.extra["theme"], "sepia");
    assert_eq!(s.agents[0].extra["icon"], "sparkle");
    let back = Settings::from_json(&s.to_json()).unwrap();
    assert_eq!(back, s);
}

#[test]
fn model_effort_and_what_was_offered_round_trip() {
    let text = r#"{"agents": [
      {"id": "codex", "name": "Codex", "command": "npx", "model": "gpt-5.2-codex",
       "effort": "high",
       "offered": {"models": [{"id": "gpt-5.2-codex", "name": "5.2 Codex"}],
                   "efforts": [{"id": "low", "name": "Low"}, {"id": "high", "name": "High"}]}},
      {"id": "agy", "name": "Agy", "command": "agy"}
    ]}"#;
    let s = Settings::from_json(text).unwrap();
    let codex = s.agent("codex").unwrap();
    assert_eq!(codex.model.as_deref(), Some("gpt-5.2-codex"));
    assert_eq!(codex.effort.as_deref(), Some("high"));
    assert_eq!(codex.offered.efforts[1], Offer::new("high", "High"));
    // An agent with none of it reads as the agent's own defaults, and writes none back.
    let agy = s.agent("agy").unwrap();
    assert_eq!((&agy.model, &agy.effort), (&None, &None));
    assert!(agy.offered.is_empty());
    let json = s.to_json();
    assert_eq!(json.matches("\"model\"").count(), 1, "{json}");
    assert_eq!(json.matches("\"offered\"").count(), 1, "{json}");
    assert_eq!(Settings::from_json(&json).unwrap(), s);
}

#[test]
fn an_offered_list_that_doesnt_read_is_dropped_not_fatal() {
    let s = Settings::from_json(
        r#"{"agents": [{"id": "a", "name": "A", "command": "a", "model": "m",
            "offered": {"models": "not a list"}}]}"#,
    )
    .unwrap();
    let a = s.agent("a").unwrap();
    assert!(a.offered.is_empty());
    assert_eq!(a.model.as_deref(), Some("m"));
}

#[test]
fn commands_round_trip_and_a_bad_entry_never_costs_the_agents() {
    let mut s = Settings::first_run(claude());
    assert!(
        !s.to_json().contains("commands"),
        "nothing written for none"
    );
    assert!(s.put_command(None, "standup", "Write my standup."));
    assert!(s.put_command(None, "recipe", "A recipe for {input}."));
    assert!(!s.put_command(None, "standup", "Another"), "taken");
    assert!(!s.put_command(Some(1), "standup", "x"), "taken too");
    assert!(s.put_command(Some(0), "daily", "Write my daily."));
    assert_eq!(s.commands[0], Command::new("daily", "Write my daily."));
    let back = Settings::from_json(&s.to_json()).unwrap();
    assert_eq!(back, s);
    assert_eq!(
        back.command("recipe").unwrap().prompt,
        "A recipe for {input}."
    );
    assert!(!s.remove_command(2), "no such place");
    assert!(s.remove_command(0));
    assert_eq!(s.commands.len(), 1);
    assert_eq!(s.commands[0].name, "recipe");

    // A hand edit: a number among them, a prompt that isn't text, a field from later.
    let s = Settings::from_json(
        r#"{"agents": [{"id": "a", "name": "A", "command": "a"}],
            "commands": [7, {"name": "x", "prompt": 3}, {"name": "y", "prompt": "Y", "icon": "star"}]}"#,
    )
    .unwrap();
    assert_eq!(s.agents.len(), 1);
    assert_eq!(s.commands.len(), 2);
    assert_eq!(s.commands[0], Command::new("x", ""));
    assert!(s.to_json().contains("\"icon\": \"star\""));
    let s = Settings::from_json(r#"{"agents": [], "commands": "none"}"#).unwrap();
    assert!(s.commands.is_empty());
}

#[test]
fn a_minimal_file_reads_with_defaults() {
    let s =
        Settings::from_json(r#"{"agents": [{"id": "a", "name": "A", "command": "a"}]}"#).unwrap();
    assert_eq!(s.version, 1);
    assert_eq!(s.default_agent.as_deref(), Some("a"));
    assert!(Settings::from_json("{}").unwrap().default_agent().is_none());
    assert!(Settings::from_json("[]").is_err());
    assert!(Settings::from_json(r#"{"agents": [{"name": "no id or command"}]}"#).is_err());
}

#[test]
fn tidy_fixes_ids_and_a_default_that_points_nowhere() {
    let mut s = Settings {
        default_agent: Some("gone".into()),
        agents: vec![
            Agent::new("", "My Agent", "x"),
            Agent::new("dup", "One", "x"),
            Agent::new("dup", "Two", "x"),
            Agent::new(" spaced ", "Three", "x"),
        ],
        ..Settings::first_run(claude())
    };
    s.tidy();
    let ids: Vec<_> = s.agents.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["my-agent", "dup", "dup-2", "spaced"]);
    assert_eq!(s.default_agent.as_deref(), Some("my-agent"));
    for bad in ["notes", "/a/../b"] {
        let mut s = Settings::first_run(claude());
        s.notes_folder = Some(bad.into());
        s.tidy();
        assert_eq!(s.notes_folder, None, "{bad}");
    }
}

#[test]
fn adding_and_removing_agents_keeps_a_valid_default() {
    let mut s = Settings::first_run(claude());
    let a = s.add_agent("Gemini CLI");
    assert_eq!(a, "gemini-cli");
    let b = s.add_agent("Gemini CLI");
    assert_eq!(b, "gemini-cli-2");
    assert!(s.set_default(&b));
    assert!(!s.set_default("nope"));
    assert!(s.remove_agent(&b));
    assert_eq!(s.default_agent.as_deref(), Some(CLAUDE_CODE_ID));
    assert!(s.remove_agent(CLAUDE_CODE_ID));
    assert_eq!(s.default_agent.as_deref(), Some("gemini-cli"));
    assert!(s.remove_agent("gemini-cli"));
    assert_eq!(s.default_agent, None);
    assert!(s.default_agent().is_none());
    assert!(!s.remove_agent("gemini-cli"));
    assert_eq!(s.add_preset(claude()), CLAUDE_CODE_ID);
    assert_eq!(s.add_preset(claude()), CLAUDE_CODE_ID);
    assert_eq!(s.agents.len(), 1, "the preset is only added once");
    assert_eq!(s.default_agent.as_deref(), Some(CLAUDE_CODE_ID));
}

#[test]
fn an_agent_without_a_command_says_so() {
    let mut a = Agent::new("x", "", " ");
    assert_eq!(a.problem().unwrap(), "Untitled agent has no start command.");
    a.command = "x".into();
    assert_eq!(a.problem(), None);
    a.env.insert("BAD NAME".into(), "1".into());
    assert!(a.problem().unwrap().contains("BAD NAME"));
}

#[test]
fn the_command_line_quotes_what_needs_it() {
    let a = Agent::new("x", "X", "/Applications/My Agent/agent").args(["--acp", "a b"]);
    assert_eq!(
        a.command_line(),
        "'/Applications/My Agent/agent' --acp 'a b'"
    );
}

#[test]
fn an_older_preset_pin_is_brought_up_to_date_and_a_changed_one_is_not() {
    let mut s = Settings::first_run(
        Agent::new(CLAUDE_CODE_ID, "Claude Code", "npx")
            .args(["-y", "@agentclientprotocol/claude-agent-acp@0.100.0"]),
    );
    assert!(s.refresh_preset(&claude()));
    assert_eq!(s.agents[0].args, claude().args);
    assert!(!s.refresh_preset(&claude()), "already current");
    // The user pointed it at a local build: leave it.
    s.agents[0].args = vec!["-y".into(), "./my-adapter".into()];
    assert!(!s.refresh_preset(&claude()));
    s.agents[0].args = vec!["--yes".into(), claude().args[1].replace("0.119.2", "0.1.0")];
    assert!(!s.refresh_preset(&claude()), "a changed flag is the user's");
}

#[test]
fn a_pin_in_the_middle_of_the_arguments_is_refreshed_too() {
    let grok = preset(presets::GROK_BUILD_ID).unwrap().agent();
    let mut old = grok.clone();
    old.args[1] = "@xai-official/grok@1.0.1".into();
    let mut s = Settings::first_run(claude());
    s.agents.push(old);
    assert!(s.refresh_presets());
    assert_eq!(s.agent(presets::GROK_BUILD_ID).unwrap().args, grok.args);
    assert!(!s.refresh_presets());
    // A changed mode is the user's.
    s.agent_mut(presets::GROK_BUILD_ID).unwrap().args[3] = "serve".into();
    s.agent_mut(presets::GROK_BUILD_ID).unwrap().args[1] = "@xai-official/grok@1.0.1".into();
    assert!(!s.refresh_presets());
    // A tag or a local path isn't an older pin.
    let mut s = Settings::first_run(claude());
    let mut tagged = preset(presets::CODEX_ID).unwrap().agent();
    tagged.args[1] = "@agentclientprotocol/codex-acp@preview".into();
    s.agents.push(tagged.clone());
    assert!(!s.refresh_presets());
    assert_eq!(s.agent(presets::CODEX_ID).unwrap(), &tagged);
}

#[test]
fn a_newer_pin_the_user_typed_is_never_moved_back() {
    let codex = preset(presets::CODEX_ID).unwrap().agent();
    let (pkg, ours) = package_and_version(&codex.args[1]).unwrap();
    let mut s = Settings::first_run(claude());
    let mut mine = codex.clone();
    mine.args[1] = format!("{pkg}@99.0.0");
    s.agents.push(mine.clone());
    assert!(!s.refresh_presets());
    assert_eq!(s.agent(presets::CODEX_ID).unwrap(), &mine);
    // A preview of the preset's own version is older than the release.
    s.agent_mut(presets::CODEX_ID).unwrap().args[1] = format!("{pkg}@{ours}-preview.3");
    assert!(s.refresh_presets());
    assert_eq!(s.agent(presets::CODEX_ID).unwrap().args, codex.args);
}

#[test]
fn versions_compare_by_their_numbers() {
    assert!(newer(Some("2.17.0"), "2.9.9"));
    assert!(newer(Some("1.0.116"), "1.0.13"));
    assert!(!newer(Some("2.17.0"), "2.18.0"));
    assert!(!newer(Some("2.17.0"), "2.17"));
    assert!(newer(Some("2.17.0"), "2.17.0-preview.1"));
    assert!(!newer(Some("2.17.0-preview.1"), "2.17.0"));
    assert!(!newer(Some("2.17.0"), "latest"));
    assert!(!newer(None, "1.0.0"));
}

#[test]
fn the_claude_preset_is_the_one_first_run_uses_in_tests() {
    assert_eq!(preset(CLAUDE_CODE_ID).unwrap().agent(), claude());
}

#[test]
fn a_custom_agent_never_takes_a_ready_made_ones_place() {
    let claude = preset(CLAUDE_CODE_ID).unwrap().agent();
    let mut s = Settings::first_run(claude);
    assert_eq!(s.add_agent("Codex"), "codex-2");
    let codex = preset(presets::CODEX_ID).unwrap().agent();
    assert_eq!(s.add_preset(codex), "codex");
}

#[test]
fn slugs_are_plain() {
    assert_eq!(slug("Claude Code"), "claude-code");
    assert_eq!(slug("  Gemini CLI (pro) "), "gemini-cli-pro");
    assert_eq!(slug("✦✦"), "agent");
}

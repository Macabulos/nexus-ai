use async_trait::async_trait;
use nexus_core::{
    offline_reply, parse_plan_json, plan_offline, PlanSource, PlanStep, TaskPlan, Tool, ToolContext, ToolOutcome,
    ToolRegistry, ToolSpec,
};
use nexus_security::Permission;
use serde_json::{json, Value};
use std::sync::Arc;

struct StubTool(&'static str);

#[async_trait]
impl Tool for StubTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(self.0, "stub tool", json!({"type": "object"}))
    }
    fn permission(&self) -> Permission {
        Permission::SystemInfo
    }
    async fn execute(&self, _args: Value, _ctx: &ToolContext) -> ToolOutcome {
        ToolOutcome::success("stub")
    }
}

fn registry() -> ToolRegistry {
    let r = ToolRegistry::new();
    for name in [
        "launch_app",
        "type_text",
        "screenshot",
        "read_screen",
        "browser_open",
        "browser_search",
        "browser_read",
        "open_url",
        "create_folder",
        "write_file",
        "list_files",
        "read_file",
        "delete_path",
        "open_folder",
        "clipboard",
        "remember",
        "recall",
        "list_windows",
        "list_processes",
        "system_info",
        "wait",
        "press_keys",
        "click_element",
        "click",
        "scroll",
        "focus_window",
        "window_action",
        "find_elements",
    ] {
        r.register(Arc::new(StubTool(name)));
    }
    r
}

fn plan(text: &str) -> TaskPlan {
    plan_offline(text).unwrap_or_else(|| panic!("expected an offline plan for: {text}"))
}

fn only_step(text: &str) -> PlanStep {
    let p = plan(text);
    assert_eq!(p.steps.len(), 1, "expected one step for {text}: {:?}", p.steps);
    p.steps.into_iter().next().unwrap()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

#[test]
fn open_app() {
    let step = only_step("Open Notepad");
    assert_eq!(step.tool, "launch_app");
    assert_eq!(s(&step.args["app"]).to_lowercase(), "notepad");
    assert_eq!(step.description, "Open Notepad");

    assert_eq!(s(&only_step("Launch the calculator app").args["app"]).to_lowercase(), "calculator");
    assert_eq!(s(&only_step("start Google Chrome").args["app"]).to_lowercase(), "google chrome");
    assert_eq!(s(&only_step("Please open Notepad.").args["app"]).to_lowercase(), "notepad");
    assert_eq!(s(&only_step("run vs code please").args["app"]).to_lowercase(), "vs code");
}

#[test]
fn screenshot_and_screen_reading() {
    for phrase in ["Take a screenshot", "Screenshot", "capture the screen", "grab a screen shot"] {
        let step = only_step(phrase);
        assert_eq!(step.tool, "screenshot", "{phrase}");
        assert_eq!(step.args, json!({}));
    }
    for phrase in ["Read the screen", "What's on my screen?", "what is on the screen"] {
        let step = only_step(phrase);
        assert_eq!(step.tool, "read_screen", "{phrase}");
        assert_eq!(step.args["include_ocr"], json!(true));
    }
}

#[test]
fn open_notepad_and_type() {
    let p = plan("Open Notepad and type Hello world");
    assert_eq!(p.steps.len(), 2);
    assert_eq!(p.steps[0].tool, "launch_app");
    assert_eq!(s(&p.steps[0].args["app"]).to_lowercase(), "notepad");
    assert_eq!(p.steps[1].tool, "type_text");
    assert_eq!(s(&p.steps[1].args["text"]), "Hello world");
    assert!(p.notes.is_empty());
    assert_eq!(p.source, PlanSource::Offline);
}

#[test]
fn quoted_text_and_commas_are_preserved() {
    let step = only_step("Type \"hello, world!\"");
    assert_eq!(step.tool, "type_text");
    assert_eq!(s(&step.args["text"]), "hello, world!");
}

#[test]
fn comma_and_then_chaining() {
    let p = plan("Open Notepad, type Hello, and press enter");
    let tools: Vec<&str> = p.steps.iter().map(|s| s.tool.as_str()).collect();
    assert_eq!(tools, vec!["launch_app", "type_text", "press_keys"]);
    assert_eq!(s(&p.steps[2].args["keys"]), "enter");

    let p = plan("Take a screenshot then wait 2 seconds");
    assert_eq!(p.steps.len(), 2);
    assert_eq!(p.steps[1].tool, "wait");
    assert_eq!(p.steps[1].args["seconds"], json!(2.0));

    let p = plan("Open Notepad\ntype Hello");
    assert_eq!(p.steps.len(), 2);
}

#[test]
fn chrome_github_readme_example() {
    let p = plan("Open Chrome, visit GitHub, search for my repository, and summarize its README.");
    let tools: Vec<&str> = p.steps.iter().map(|s| s.tool.as_str()).collect();
    assert_eq!(tools, vec!["launch_app", "browser_open", "browser_search"]);
    assert_eq!(s(&p.steps[0].args["app"]).to_lowercase(), "chrome");
    assert_eq!(s(&p.steps[1].args["url"]), "https://GitHub.com");
    assert_eq!(s(&p.steps[2].args["query"]), "my repository");
    // The summary part needs a model; the planner says so instead of dropping it silently.
    assert_eq!(p.notes.len(), 1);
    assert!(p.notes[0].contains("summarize its README"), "{:?}", p.notes);
    assert!(p.notes[0].contains("AI model"));
}

#[test]
fn browse_search_and_read_page() {
    let step = only_step("Go to example.com");
    assert_eq!(step.tool, "browser_open");
    assert_eq!(s(&step.args["url"]), "https://example.com");

    let step = only_step("visit https://rust-lang.org/learn");
    assert_eq!(step.tool, "browser_open");
    assert_eq!(s(&step.args["url"]), "https://rust-lang.org/learn");

    let step = only_step("go to github");
    assert_eq!(step.tool, "browser_open");
    assert_eq!(s(&step.args["url"]), "https://github.com");

    let step = only_step("Search the web for Rust tutorials");
    assert_eq!(step.tool, "browser_search");
    assert_eq!(s(&step.args["query"]), "Rust tutorials");

    let step = only_step("google best pizza near me");
    assert_eq!(step.tool, "browser_search");
    assert_eq!(s(&step.args["query"]), "best pizza near me");

    let step = only_step("read the page");
    assert_eq!(step.tool, "browser_read");

    // Combined: navigate then read.
    let p = plan("Go to example.com and read the page");
    let tools: Vec<&str> = p.steps.iter().map(|s| s.tool.as_str()).collect();
    assert_eq!(tools, vec!["browser_open", "browser_read"]);
}

#[test]
fn open_url_uses_default_browser() {
    let step = only_step("Open example.com");
    assert_eq!(step.tool, "open_url");
    assert_eq!(s(&step.args["url"]), "https://example.com");
}

#[test]
fn folders_and_files() {
    let step = only_step("Create a folder called Projects on my desktop");
    assert_eq!(step.tool, "create_folder");
    assert_eq!(s(&step.args["path"]), "{desktop}/Projects");

    let step = only_step("make a folder named Tax 2026 in my documents");
    assert_eq!(step.tool, "create_folder");
    assert_eq!(s(&step.args["path"]), "{documents}/Tax 2026");

    let step = only_step("Write a file called plan.txt with content Buy milk");
    assert_eq!(step.tool, "write_file");
    assert_eq!(s(&step.args["path"]), "{desktop}/plan.txt");
    assert_eq!(s(&step.args["content"]), "Buy milk");

    let step = only_step("write a text file named notes.txt on my desktop with content \"hello, world\"");
    assert_eq!(step.tool, "write_file");
    assert_eq!(s(&step.args["path"]), "{desktop}/notes.txt");
    assert_eq!(s(&step.args["content"]), "hello, world");

    let step = only_step("create a file todo.md in my downloads");
    assert_eq!(step.tool, "write_file");
    assert_eq!(s(&step.args["path"]), "{downloads}/todo.md");
    assert_eq!(s(&step.args["content"]), "");

    let step = only_step("download https://example.com/a.pdf to my desktop");
    assert_eq!(step.tool, "browser_download");
    assert_eq!(s(&step.args["url"]), "https://example.com/a.pdf");
    assert_eq!(s(&step.args["path"]), "{desktop}");
    assert_eq!(s(&only_step("Download example.com/a.pdf").args["path"]), "{downloads}");
    assert!(plan_offline("download the latest report").is_none());

    let step = only_step("read the file notes.txt");
    assert_eq!(step.tool, "read_file");
    assert_eq!(s(&step.args["path"]), "{documents}/notes.txt");

    let step = only_step("list files in my downloads");
    assert_eq!(step.tool, "list_files");
    assert_eq!(s(&step.args["path"]), "{downloads}");

    let step = only_step("List files");
    assert_eq!(step.tool, "list_files");
    assert_eq!(s(&step.args["path"]), "{desktop}");

    let step = only_step("Delete the file old.txt from my documents".replace(" from my documents", "").as_str());
    assert_eq!(step.tool, "delete_path");
    assert_eq!(s(&step.args["path"]), "{documents}/old.txt");

    let step = only_step("open the folder downloads");
    assert_eq!(step.tool, "open_folder");
    assert_eq!(s(&step.args["path"]), "{downloads}");

    let step = only_step("open my documents");
    assert_eq!(step.tool, "open_folder");
    assert_eq!(s(&step.args["path"]), "{documents}");

    let step = only_step("open the downloads folder");
    assert_eq!(step.tool, "open_folder");
    assert_eq!(s(&step.args["path"]), "{downloads}");
}

#[test]
fn keyboard_mouse_and_elements() {
    let step = only_step("Click the Save button");
    assert_eq!(step.tool, "click_element");
    assert_eq!(s(&step.args["query"]), "Save");

    let step = only_step("click Login");
    assert_eq!(step.tool, "click_element");
    assert_eq!(s(&step.args["query"]), "Login");

    let step = only_step("Press the Submit button");
    assert_eq!(step.tool, "click_element");
    assert_eq!(s(&step.args["query"]), "Submit");

    let step = only_step("Press ctrl+s");
    assert_eq!(step.tool, "press_keys");
    assert_eq!(s(&step.args["keys"]), "ctrl+s");

    let step = only_step("press ctrl+shift+esc");
    assert_eq!(step.tool, "press_keys");
    assert_eq!(s(&step.args["keys"]), "ctrl+shift+esc");

    let step = only_step("press enter");
    assert_eq!(step.tool, "press_keys");
    assert_eq!(s(&step.args["keys"]), "enter");

    let step = only_step("click at 100, 200");
    assert_eq!(step.tool, "click");
    assert_eq!(step.args["x"], json!(100));
    assert_eq!(step.args["y"], json!(200));

    let step = only_step("double-click 640 480");
    assert_eq!(step.tool, "click");
    assert_eq!(step.args["double"], json!(true));

    let step = only_step("scroll down");
    assert_eq!(step.tool, "scroll");
    assert_eq!(s(&step.args["direction"]), "down");
    assert_eq!(step.args["amount"], json!(3));

    let step = only_step("scroll up 7 notches");
    assert_eq!(step.args["amount"], json!(7));

    let step = only_step("find Save on screen");
    assert_eq!(step.tool, "find_elements");
    assert_eq!(s(&step.args["query"]), "Save");
}

#[test]
fn window_controls() {
    let step = only_step("Focus Notepad");
    assert_eq!(step.tool, "focus_window");
    assert_eq!(s(&step.args["title"]), "Notepad");

    let step = only_step("switch to Excel");
    assert_eq!(step.tool, "focus_window");
    assert_eq!(s(&step.args["title"]), "Excel");

    let step = only_step("Close Notepad");
    assert_eq!(step.tool, "window_action");
    assert_eq!(s(&step.args["action"]), "close");
    assert_eq!(s(&step.args["title"]), "Notepad");

    let step = only_step("minimize the calculator window");
    assert_eq!(step.tool, "window_action");
    assert_eq!(s(&step.args["action"]), "minimize");
    assert_eq!(s(&step.args["title"]), "calculator");

    let step = only_step("maximize Notepad");
    assert_eq!(step.tool, "window_action");
    assert_eq!(s(&step.args["action"]), "maximize");
}

#[test]
fn clipboard_and_memory() {
    let step = only_step("Copy hello world to the clipboard");
    assert_eq!(step.tool, "clipboard");
    assert_eq!(s(&step.args["action"]), "write");
    assert_eq!(s(&step.args["text"]), "hello world");

    let step = only_step("What's in my clipboard?");
    assert_eq!(step.tool, "clipboard");
    assert_eq!(s(&step.args["action"]), "read");

    let step = only_step("Remember that I prefer short answers");
    assert_eq!(step.tool, "remember");
    assert_eq!(s(&step.args["text"]), "I prefer short answers");

    let step = only_step("what do you remember?");
    assert_eq!(step.tool, "recall");
}

#[test]
fn system_information_commands() {
    assert_eq!(only_step("List open windows").tool, "list_windows");
    assert_eq!(only_step("What windows are open?").tool, "list_windows");
    assert_eq!(only_step("List running processes").tool, "list_processes");
    assert_eq!(only_step("what's running?").tool, "list_processes");
    assert_eq!(only_step("system info").tool, "system_info");
    assert_eq!(only_step("What time is it?").tool, "system_info");
    assert_eq!(only_step("Wait 1.5 seconds").tool, "wait");
    assert_eq!(only_step("wait 3s").args["seconds"], json!(3.0));
}

#[test]
fn non_commands_return_none_and_get_offline_replies() {
    assert!(plan_offline("").is_none());
    assert!(plan_offline("Tell me a joke").is_none());
    assert!(plan_offline("What is the capital of France?").is_none());

    let hello = offline_reply("Hello");
    assert!(hello.contains("I am NEXUS"), "{hello}");
    let help = offline_reply("What can you do?");
    assert!(help.contains("Open Notepad and type Hello world"), "{help}");
    assert!(help.contains("AI Engine"), "{help}");
    let model = offline_reply("Which model do you use?");
    assert!(model.contains("offline planner"), "{model}");
    assert!(model.contains("Settings > AI Engine"), "{model}");
    let other = offline_reply("Tell me a joke");
    assert!(other.contains("AI model"), "{other}");
    assert_eq!(offline_reply("thanks"), "You are welcome.");
}

#[test]
fn mixed_commands_keep_notes_for_unhandled_parts() {
    let p = plan("Take a screenshot and tell me a joke");
    assert_eq!(p.steps.len(), 1);
    assert_eq!(p.steps[0].tool, "screenshot");
    assert_eq!(p.notes.len(), 1);
    assert!(p.notes[0].contains("tell me a joke"), "{:?}", p.notes);
}

// ---------------------------------------------------------------------------
// Model plan parsing
// ---------------------------------------------------------------------------

#[test]
fn parses_plain_json_plan() {
    let reg = registry();
    let text = r#"{"goal":"Open Notepad","reply":"","steps":[{"tool":"launch_app","args":{"app":"notepad"},"description":"Open Notepad"},{"tool":"type_text","args":{"text":"Hello"},"description":"Type Hello"}]}"#;
    let plan = parse_plan_json(text, &reg, "Open Notepad and type Hello").unwrap();
    assert_eq!(plan.source, PlanSource::Model);
    assert_eq!(plan.goal, "Open Notepad");
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(plan.steps[0].tool, "launch_app");
    assert_eq!(plan.steps[0].args["app"], "notepad");
    assert_eq!(plan.steps[1].args["text"], "Hello");
    assert!(plan.reply.is_none());
    assert!(plan.notes.is_empty());
}

#[test]
fn parses_fenced_json_with_surrounding_text() {
    let reg = registry();
    let text = "Sure, here is the plan:\n```json\n{\"steps\":[{\"tool\":\"screenshot\",\"args\":{}}]}\n```\n";
    let plan = parse_plan_json(text, &reg, "Take a screenshot").unwrap();
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].tool, "screenshot");
    assert_eq!(plan.steps[0].description, "Run screenshot");
    assert_eq!(plan.goal, "Take a screenshot");
}

#[test]
fn parses_reply_only_plan() {
    let reg = registry();
    let plan = parse_plan_json(r#"{"reply":"Paris is the capital of France.","steps":[]}"#, &reg, "capital?").unwrap();
    assert!(plan.steps.is_empty());
    assert_eq!(plan.reply.as_deref(), Some("Paris is the capital of France."));
}

#[test]
fn accepts_null_or_missing_args() {
    let reg = registry();
    let plan = parse_plan_json(r#"{"steps":[{"tool":"screenshot"},{"tool":"list_windows","args":null}]}"#, &reg, "x").unwrap();
    assert_eq!(plan.steps[0].args, json!({}));
    assert_eq!(plan.steps[1].args, json!({}));
}

#[test]
fn rejects_unknown_tools() {
    let reg = registry();
    let err = parse_plan_json(
        r#"{"steps":[{"tool":"format_disk","args":{},"description":"bad"}]}"#,
        &reg,
        "x",
    )
    .unwrap_err();
    assert!(err.contains("unknown tool \"format_disk\""), "{err}");
}

#[test]
fn rejects_bad_json_bad_args_and_empty_plans() {
    let reg = registry();
    let err = parse_plan_json("I cannot do that.", &reg, "x").unwrap_err();
    assert!(err.contains("did not contain a JSON object"), "{err}");

    let err = parse_plan_json("{not json}", &reg, "x").unwrap_err();
    assert!(err.contains("did not contain a JSON object") || err.contains("invalid format"), "{err}");

    let err = parse_plan_json(r#"{"steps":[{"tool":"click","args":[1,2]}]}"#, &reg, "x").unwrap_err();
    assert!(err.contains("must be a JSON object"), "{err}");

    let err = parse_plan_json(r#"{"goal":"x","steps":[]}"#, &reg, "x").unwrap_err();
    assert!(err.contains("no steps and no reply"), "{err}");
}

#[test]
fn parses_json_with_braces_inside_strings() {
    let reg = registry();
    let text = r#"{"reply":"Use {curly} braces carefully.","steps":[]}"#;
    let plan = parse_plan_json(text, &reg, "x").unwrap();
    assert_eq!(plan.reply.as_deref(), Some("Use {curly} braces carefully."));
}

#[test]
fn emails_open_as_a_filled_in_gmail_message() {
    let gmail = "https://mail.google.com/mail/?view=cm&fs=1";
    for (said, query) in [
        ("I want you to message this person in email", ""),
        ("Write an email.", ""),
        ("Message John in email saying I will be late and then open the door. Thanks!", "&body=I+will+be+late+and+then+open+the+door.+Thanks%21"),
        ("Email john dot smith at gmail dot com, saying hello & welcome", "&to=john.smith%40gmail.com&body=Hello+%26+welcome"),
        ("Please send an email to Ana@Example.com about the meeting saying see you at 5", "&to=ana%40example.com&su=The+meeting&body=See+you+at+5"),
        ("message ana@example.com in gmail and tell her that I am home", "&to=ana%40example.com&body=I+am+home"),
        ("Email John, I am sick today", "&body=I+am+sick+today"),
    ] {
        let plan = plan_offline(said).unwrap_or_else(|| panic!("no plan: {said}"));
        assert_eq!(plan.steps.len(), 1, "{said}");
        assert_eq!(plan.steps[0].tool, "open_url", "{said}");
        assert_eq!(plan.steps[0].args["url"], format!("{gmail}{query}"), "{said}");
    }
    for other in ["Open Notepad and type email John", "How do I send an email to John?", "Create an email folder on my desktop"] {
        let steps = plan_offline(other).map(|p| p.steps).unwrap_or_default();
        assert!(steps.iter().all(|s| s.tool != "open_url"), "{other}");
    }
}

#[test]
fn the_system_info_question_from_the_readme_works() {
    for said in ["What is my system info?", "what's my system information", "show system info", "System info"] {
        let plan = plan_offline(said).unwrap_or_else(|| panic!("no plan: {said}"));
        assert_eq!(plan.steps[0].tool, "system_info", "{said}");
    }
}

#[test]
fn drawing_commands() {
    for (said, args) in [
        ("Circle the Save button", json!({"shape": "circle", "target": "Save", "text": "Save"})),
        ("Draw an arrow to File", json!({"shape": "arrow", "target": "File", "text": "File"})),
        ("show me where the Sign in button is", json!({"shape": "arrow", "target": "Sign in", "text": "Sign in"})),
        ("Highlight Bold on my screen", json!({"shape": "box", "target": "Bold", "text": "Bold"})),
        ("Draw a circle on the screen", json!({"shape": "circle"})),
        ("Write good morning on the screen", json!({"shape": "text", "text": "good morning"})),
        ("Clear the drawings", json!({"clear": true})),
    ] {
        let plan = plan_offline(said).unwrap_or_else(|| panic!("no plan: {said}"));
        assert_eq!((plan.steps[0].tool.as_str(), &plan.steps[0].args), ("draw_on_screen", &args), "{said}");
    }
    for other in ["What is on my screen", "Delete the file notes.txt", "Show windows", "Find Save on my screen"] {
        let steps = plan_offline(other).map(|p| p.steps).unwrap_or_default();
        assert!(steps.iter().all(|s| s.tool != "draw_on_screen"), "{other}");
    }
}

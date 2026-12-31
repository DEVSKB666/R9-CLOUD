//! `r9-cloud-server --ai-selftest [question | jobs | picture | models | try <model>…]`:
//! ask the assistant real questions with the models set in Admin, to see what
//! a user would get. `writer=`, `planner=` and `checker=` before a question ask
//! it with other models; `models` lists them and `try` sees which answer.
//!
//! It runs inside the API container, where the key is, and prints the answers,
//! the pages they rest on, what the checks did and how long each step took;
//! never the key. Skills that need the desktop app (the library, measuring a
//! preview) are not offered here.
use crate::{ai_chat, ai_router, ai_skills, ai_web, AppState};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Instant};

/// A song's key, today's facts, an English question, one with no answer, and something to write.
const QUESTIONS: &[&str] = &[
    "เพลง Blinding Lights ของ The Weeknd คีย์อะไร กี่ BPM",
    "ตอนนี้ FL Studio เวอร์ชันล่าสุดคืออะไร ออกเมื่อไหร่",
    "What is sidechain compression and who used it first?",
    "เพลง Zqxv Moonlit Harbor ของวง Kravolith Nine ออกปีไหน",
    "แต่งท่อนฮุกแนวซินธ์เวฟเกี่ยวกับทะเลตอนเย็นให้หน่อย",
];

pub async fn run(s: &AppState, only: Option<String>) -> anyhow::Result<()> {
    let Some((key, model)) = ai_router::task_ready(s, "chat").await? else {
        println!("The assistant is off: no key, no model, or today's limit is used up.");
        return Ok(());
    };
    let mut settings = crate::admin_modules::setting(s, "ai").await;
    let asked = only.unwrap_or_default();
    let mut words: Vec<&str> = Vec::new();
    for word in asked.split_whitespace() {
        match word.split_once('=') {
            Some(("writer", m)) => settings["answerModel"] = json!(m),
            Some(("planner", m)) => settings["plannerModel"] = json!(m),
            Some(("checker", m)) => settings["verifierModel"] = json!(m),
            _ => words.push(word),
        }
    }
    let asked = words.join(" ");
    match words.first().copied().unwrap_or_default() {
        "jobs" => println!("{}", serde_json::to_string_pretty(&ai_web::jobs(s, &key, &model).await)?),
        "models" => println!("{}", ai_router::models(s, &key).await?.join("\n")),
        "try" => {
            let tries = words[1..].iter().map(|m| try_model(s, &key, m));
            futures_util::future::join_all(tries).await;
        }
        "picture" => {
            let started = Instant::now();
            match ai_web::draw(s, &key, "A calm sea at sunset, retro synthwave album cover", "1024x1024").await {
                Ok(Some((src, model))) => println!("picture by {model}: {} KB of {} in {:.1}s", src.len() * 3 / 4 / 1024, src.split(';').next().unwrap_or_default(), started.elapsed().as_secs_f32()),
                Ok(None) => println!("no picture model"),
                Err(error) => println!("! {error:#}"),
            }
        }
        "" => {
            for question in QUESTIONS {
                ask(s, &key, &model, &settings, question).await;
            }
        }
        _ => ask(s, &key, &model, &settings, &asked).await,
    }
    Ok(())
}

/// Whether a model answers at all, how fast, and whether it keeps to a format.
async fn try_model(s: &AppState, key: &str, model: &str) {
    let started = Instant::now();
    let ask = vec![json!({ "role": "user", "content": "Reply with JSON only: {\"ok\": true, \"thai\": \"<the word for sea in Thai>\"}" })];
    let said = ai_router::converse_within(s, key, model, "You follow the format exactly.", ask, 400, 40).await;
    let said = said.unwrap_or_else(|error| format!("! {error:#}"));
    println!("{:>5.1}s {model}: {}", started.elapsed().as_secs_f32(), said.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect::<String>());
}

async fn ask(s: &AppState, key: &str, model: &str, settings: &Value, question: &str) {
    println!("\n=== {question}");
    let offered = ["web_search", "read_page", "make_image"].map(str::to_owned);
    let mut rounds: Vec<ai_skills::ToolRound> = Vec::new();
    let mut pages: HashMap<String, (String, String)> = HashMap::new();
    let whole = Instant::now();
    loop {
        let started = Instant::now();
        let input = ai_chat::Input::question(question, rounds.clone());
        let messages = vec![json!({ "role": "user", "content": question })];
        let reply = match ai_chat::answer_step(s, key.to_owned(), model.to_owned(), settings.clone(), &input, messages, &offered).await {
            Ok(reply) => reply,
            Err(error) => {
                println!("! {} {}", error.1, error.2);
                return;
            }
        };
        println!("  model {:.1}s", started.elapsed().as_secs_f32());
        let Some(calls) = reply["skills"].as_array().cloned() else {
            println!("{}", reply["say"].as_str().unwrap_or_default());
            println!("  checked: {}  second opinion: {}", reply["checked"], reply["verified"]);
            for block in reply["blocks"].as_array().into_iter().flatten() {
                for page in block["refs"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if let Some((title, url)) = pages.get(page) {
                        println!("  source: {title} <{url}>");
                    }
                }
            }
            println!("  next: {}", reply["followUps"]);
            println!("  total {:.1}s", whole.elapsed().as_secs_f32());
            return;
        };
        let mut results = Vec::new();
        for call in &calls {
            let started = Instant::now();
            let result = run_skill(s, key, call, pages.len() + 1, &mut pages).await;
            let read = result["data"]["pages"].as_array().map_or(0, |p| p.iter().filter(|p| p["text"].is_string()).count());
            println!("  {} {} -> {} pages, {read} read, by {} in {:.1}s", call["name"], call["args"], result["data"]["pages"].as_array().map_or(0, Vec::len), result["data"]["by"], started.elapsed().as_secs_f32());
            results.push(result);
        }
        rounds.push(ai_skills::ToolRound { calls, results });
    }
}

/// A skill the way the app runs it (`src/app/assistant/skills.ts`).
async fn run_skill(s: &AppState, key: &str, call: &Value, n: usize, pages: &mut HashMap<String, (String, String)>) -> Value {
    let args = &call["args"];
    match call["name"].as_str().unwrap_or_default() {
        "web_search" => {
            let more = args["more"].as_array().into_iter().flatten();
            let queries: Vec<String> = std::iter::once(&args["query"]).chain(more).filter_map(Value::as_str).map(str::to_owned).collect();
            let found = ai_web::look_up(s, key, &queries, args["read"].as_f64().unwrap_or(2.0) as usize, args["fresh"] == true).await;
            let mut listed = found.results;
            for (at, page) in listed.iter_mut().enumerate() {
                let name = format!("page:{n}.{}", at + 1);
                pages.insert(name.clone(), (page["title"].as_str().unwrap_or_default().into(), page["url"].as_str().unwrap_or_default().into()));
                page["ref"] = json!(name);
            }
            let refs: Vec<Value> = std::iter::once(json!(format!("web:{n}"))).chain(listed.iter().map(|p| p["ref"].clone())).collect();
            json!({ "ok": true, "refs": refs, "data": { "ref": format!("web:{n}"), "queries": queries, "by": found.by, "summary": found.summary, "pages": listed } })
        }
        "read_page" => {
            let name = args["page"].as_str().unwrap_or_default();
            let Some((title, url)) = pages.get(name) else { return json!({ "ok": false, "error": "That page is not in this conversation" }) };
            match ai_web::read_page(s, key, url).await {
                Ok(page) => json!({ "ok": true, "refs": [name], "data": { "ref": name, "title": title, "url": url, "text": page.text, "by": page.by } }),
                Err(error) => json!({ "ok": false, "error": error.to_string() }),
            }
        }
        _ => json!({ "ok": false, "error": "Not available here" }),
    }
}

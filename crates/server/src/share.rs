//! Public, read-only share pages for Project Library projects (Phase 4).
//!
//! These two routes carry NO authentication: access is by an unguessable token.
//! They read through the server's own connection and return only a safe subset
//! of a project — never its owner, source key or checksums — with short-lived
//! presigned URLs for the cover and sample previews. A revoked or unknown token
//! is a plain 404.

use crate::{error::ApiResult, storage, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Html,
    Json,
};
use serde_json::{json, Value};
use sqlx::Row;

fn token_ok(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn presign_get(s: &AppState, key: &str) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    storage::presign_project(&s.config, "GET", key, 3600).ok()
}

async fn resolve(s: &AppState, token: &str) -> Option<String> {
    if !token_ok(token) {
        return None;
    }
    let project: Result<Option<String>, _> = sqlx::query_scalar("SELECT project_id FROM project_shares WHERE token=$1 AND revoked=0")
        .bind(token)
        .fetch_optional(&s.db)
        .await;
    project.ok().flatten()
}

/// `GET /v1/share/projects/{token}` — the public JSON for a shared project.
pub async fn shared_project(State(s): State<AppState>, Path(token): Path<String>) -> Result<Json<Value>, StatusCode> {
    let project = resolve(&s, &token).await.ok_or(StatusCode::NOT_FOUND)?;
    build(&s, &project).await.map(Json).map_err(|_| StatusCode::NOT_FOUND)
}

async fn build(s: &AppState, project: &str) -> ApiResult<Value> {
    let row = sqlx::query("SELECT title,category,bpm,audio_key,cover_object_key,daw_version,byte_size AS bytes,sample_count,plugin_count FROM projects WHERE id=$1 AND status='ready'")
        .bind(project)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(crate::error::ApiError::not_found)?;
    let cover: Option<String> = row.try_get("cover_object_key")?;

    let sample_rows = sqlx::query(
        "SELECT a.filename,a.instrument,a.sound_types,a.duration,a.preview_object_key,w.peaks AS wf_peaks \
         FROM project_assets a \
         LEFT JOIN project_sample_waveforms pw ON pw.project_asset_id=a.id \
         LEFT JOIN waveform_peak_cache w ON w.content_key=pw.content_key \
         WHERE a.project_id=$1 AND a.kind='sample' ORDER BY a.filename LIMIT 500",
    )
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    let samples: Vec<Value> = sample_rows
        .iter()
        .map(|r| {
            let preview: Option<String> = r.try_get("preview_object_key").ok().flatten();
            json!({
                "filename": r.try_get::<String,_>("filename").unwrap_or_default(),
                "instrument": r.try_get::<String,_>("instrument").unwrap_or_default(),
                "soundTypes": serde_json::from_str::<Value>(&r.try_get::<String,_>("sound_types").unwrap_or_default()).unwrap_or(json!([])),
                "duration": r.try_get::<Option<f64>,_>("duration").ok().flatten(),
                "previewUrl": preview.as_deref().and_then(|k| presign_get(s, k)),
                "waveform": r.try_get::<Option<String>,_>("wf_peaks").ok().flatten(),
            })
        })
        .collect();

    let plugin_rows = sqlx::query(
        "SELECT pp.display_name,pp.kind,pi.object_key AS icon_object_key \
         FROM project_plugins pp LEFT JOIN plugin_icons pi ON pi.plugin_key=pp.plugin_key \
         WHERE pp.project_id=$1 ORDER BY CASE pp.kind WHEN 'instrument' THEN 0 ELSE 1 END, LOWER(pp.display_name)",
    )
    .bind(project)
    .fetch_all(&s.db)
    .await?;
    let plugins: Vec<Value> = plugin_rows
        .iter()
        .map(|r| {
            let icon: Option<String> = r.try_get("icon_object_key").ok().flatten();
            json!({
                "displayName": r.try_get::<String,_>("display_name").unwrap_or_default(),
                "kind": r.try_get::<String,_>("kind").unwrap_or_default(),
                "iconUrl": icon.as_deref().and_then(|k| presign_get(s, k)),
            })
        })
        .collect();

    Ok(json!({
        "title": row.try_get::<String,_>("title")?,
        "category": row.try_get::<String,_>("category")?,
        "daw": "FL Studio",
        "dawVersion": row.try_get::<String,_>("daw_version")?,
        "bpm": row.try_get::<Option<f64>,_>("bpm")?,
        "key": row.try_get::<Option<String>,_>("audio_key")?,
        "bytes": row.try_get::<i64,_>("bytes")?,
        "sampleCount": row.try_get::<i64,_>("sample_count")?,
        "pluginCount": row.try_get::<i64,_>("plugin_count")?,
        "coverUrl": cover.as_deref().and_then(|k| presign_get(s, k)),
        "samples": samples,
        "plugins": plugins,
    }))
}

/// `GET /share/{token}` — a self-contained public page that renders the JSON.
pub async fn shared_page(State(s): State<AppState>, Path(token): Path<String>) -> Html<String> {
    if resolve(&s, &token).await.is_none() {
        return Html(PAGE_404.to_string());
    }
    Html(PAGE.replace("__TOKEN__", &token))
}

const PAGE_404: &str = r#"<!doctype html><html lang="th"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>ไม่พบลิงก์</title><body style="margin:0;background:#09090b;color:#f4f4f5;font-family:system-ui,'IBM Plex Sans Thai',sans-serif;display:grid;place-items:center;height:100vh"><div style="text-align:center"><h1 style="font-size:20px">ลิงก์นี้ใช้ไม่ได้แล้ว</h1><p style="color:#a1a1aa">เจ้าของอาจยกเลิกการแชร์ หรือลิงก์ไม่ถูกต้อง</p></div></body></html>"#;

const PAGE: &str = r###"<!doctype html>
<html lang="th">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="robots" content="noindex">
<title>R9CLOUD · โปรเจกต์ที่แชร์</title>
<style>
:root{--bg:#09090b;--surface:#18181b;--surface2:#27272a;--border:#27272a;--fg:#f4f4f5;--muted:#a1a1aa;--primary:#635bff}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font-family:system-ui,-apple-system,'IBM Plex Sans Thai',sans-serif;line-height:1.5}
.wrap{max-width:1000px;margin:0 auto;padding:24px 20px 64px}
.brand{display:flex;align-items:center;gap:8px;color:var(--muted);font-size:13px;font-weight:600;letter-spacing:.02em;margin-bottom:20px}
.brand b{color:var(--fg)}
.hero{display:flex;gap:20px;flex-wrap:wrap;background:var(--surface);border:1px solid var(--border);border-radius:14px;overflow:hidden}
.cover{width:220px;aspect-ratio:1;flex:none;background:var(--surface2);object-fit:cover}
.cover.ph{background:linear-gradient(135deg,#635bff,#2b2a55);display:grid;place-items:center;color:#fff;font-size:48px;font-weight:700}
.hero .info{padding:20px;min-width:0;flex:1}
h1{font-size:26px;margin:.2em 0 .3em;letter-spacing:-.01em}
.tags{display:flex;gap:8px;flex-wrap:wrap;margin-bottom:10px}
.tag{font-size:12px;font-weight:600;padding:4px 9px;border-radius:6px;background:var(--surface2);color:var(--muted)}
.tag.p{background:rgba(99,91,255,.16);color:#b3adff}
.meta{color:var(--muted);font-size:13px;font-variant-numeric:tabular-nums}
.tabs{display:flex;gap:4px;border-bottom:1px solid var(--border);margin:28px 0 18px}
.tabs button{background:none;border:0;border-bottom:2px solid transparent;color:var(--muted);font:inherit;font-size:14px;padding:10px 12px;cursor:pointer}
.tabs button.on{color:var(--fg);border-color:var(--primary)}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(200px,1fr));gap:12px}
.pcard{display:flex;align-items:center;gap:12px;background:var(--surface);border:1px solid var(--border);border-radius:12px;padding:12px}
.picon{width:46px;height:46px;border-radius:9px;flex:none;object-fit:cover}
.picon.ph{display:grid;place-items:center;color:#fff;font-weight:700;font-size:14px;background:linear-gradient(135deg,#635bff,#2b2a55)}
.srow{display:flex;align-items:center;gap:12px;padding:10px 12px;border-top:1px solid var(--border)}
.srow:first-child{border-top:0}
.play{width:34px;height:34px;border-radius:8px;border:1px solid var(--border);background:var(--surface2);color:var(--fg);cursor:pointer;flex:none;font-size:14px}
.play.on{background:var(--primary);border-color:var(--primary);color:#fff}
.wave{height:30px;width:150px;display:flex;align-items:center;gap:1px;flex:none}
.wave i{flex:1;background:#3f3f46;border-radius:2px;min-height:3px}
.srow.on .wave i{background:var(--primary)}
.panel{background:var(--surface);border:1px solid var(--border);border-radius:12px;overflow:hidden}
.muted{color:var(--muted);font-size:13px}
.trunc{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
footer{margin-top:40px;color:var(--muted);font-size:12px;text-align:center}
.hide{display:none}
</style>
</head>
<body>
<div class="wrap">
  <div class="brand">R9<b>CLOUD</b> · Project Library</div>
  <div id="app" class="muted">กำลังโหลด…</div>
  <footer>แชร์แบบอ่านอย่างเดียวผ่าน R9CLOUD</footer>
</div>
<script>
const TOKEN="__TOKEN__";
const esc=s=>String(s==null?"":s).replace(/[&<>"]/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;"}[c]));
const fmtBytes=n=>{if(!n)return"0 B";const u=["B","KB","MB","GB"];let i=Math.floor(Math.log(n)/Math.log(1024));return (n/Math.pow(1024,i)).toFixed(i?1:0)+" "+u[i]};
const fmtDur=s=>{if(!s)return"—";const m=Math.floor(s/60),x=Math.round(s%60);return m+":"+String(x).padStart(2,"0")};
const initials=t=>{const w=(t||"?").trim().split(/[\s_-]+/).filter(Boolean);return ((w[0]||"?")[0]+(w[1]?w[1][0]:(w[0]||"  ")[1]||"")).toUpperCase()};
function bars(b64){if(!b64)return"";let s;try{s=atob(b64)}catch(e){return""}const out=[];const step=Math.max(1,Math.floor(s.length/2/60));for(let i=0;i+1<s.length;i+=2*step){const lo=(s.charCodeAt(i)<<24)>>24,hi=(s.charCodeAt(i+1)<<24)>>24;const p=Math.max(Math.abs(lo),Math.abs(hi))/127;out.push('<i style="height:'+Math.max(10,Math.round(p*100))+'%"></i>')}return out.join("")}
let audio,playingBtn;
function toggle(btn,url){if(!url)return;audio=audio||new Audio();if(playingBtn===btn){audio.pause();setOn(btn,false);playingBtn=null;return}if(playingBtn)setOn(playingBtn,false);audio.src=url;audio.onended=()=>{setOn(btn,false);playingBtn=null};audio.play().then(()=>{setOn(btn,true);playingBtn=btn}).catch(()=>{})}
function setOn(btn,on){btn.classList.toggle("on",on);btn.textContent=on?"❚❚":"►";btn.closest(".srow").classList.toggle("on",on)}
fetch("/v1/share/projects/"+encodeURIComponent(TOKEN)).then(r=>r.ok?r.json():Promise.reject()).then(render).catch(()=>{document.getElementById("app").textContent="โหลดโปรเจกต์ไม่สำเร็จ"});
function render(p){
  const cover=p.coverUrl?'<img class="cover" src="'+esc(p.coverUrl)+'" alt="">':'<div class="cover ph">'+esc(initials(p.title))+'</div>';
  const meta=[p.sampleCount+" แซมเปิล",p.pluginCount+" ปลั๊กอิน",fmtBytes(p.bytes)].join(" · ");
  const hero='<div class="hero">'+cover+'<div class="info"><div class="tags">'+
    (p.category?'<span class="tag">'+esc(p.category)+'</span>':'')+'<span class="tag p">FL Studio '+esc(p.dawVersion||"")+'</span>'+
    (p.bpm?'<span class="tag">'+Math.round(p.bpm)+' BPM</span>':'')+(p.key?'<span class="tag">'+esc(p.key)+'</span>':'')+
    '</div><h1>'+esc(p.title)+'</h1><div class="meta">'+esc(meta)+'</div></div></div>';
  const samples=(p.samples||[]).map(s=>'<div class="srow"><button class="play" onclick=\'toggle(this,'+JSON.stringify(s.previewUrl||"")+')\'>►</button><div class="wave">'+bars(s.waveform)+'</div><div style="min-width:0;flex:1"><div class="trunc">'+esc(s.filename)+'</div><div class="muted">'+esc(s.instrument||"")+'</div></div><div class="muted">'+fmtDur(s.duration)+'</div></div>').join("")||'<div class="srow muted">ไม่มีแซมเปิล</div>';
  const plugins=(p.plugins||[]).map(pl=>'<div class="pcard">'+(pl.iconUrl?'<img class="picon" src="'+esc(pl.iconUrl)+'">':'<div class="picon ph">'+esc(initials(pl.displayName))+'</div>')+'<div style="min-width:0"><div class="trunc">'+esc(pl.displayName)+'</div><div class="muted">'+esc(({instrument:"เครื่องดนตรี",effect:"เอฟเฟกต์"})[pl.kind]||"ปลั๊กอิน")+'</div></div></div>').join("")||'<div class="muted">ไม่พบปลั๊กอิน</div>';
  document.getElementById("app").className="";
  document.getElementById("app").innerHTML=hero+
    '<div class="tabs"><button class="on" data-t="s">แซมเปิล</button><button data-t="p">ปลั๊กอิน</button></div>'+
    '<div id="t-s" class="panel">'+samples+'</div>'+
    '<div id="t-p" class="grid hide">'+plugins+'</div>';
  document.querySelectorAll(".tabs button").forEach(b=>b.onclick=()=>{document.querySelectorAll(".tabs button").forEach(x=>x.classList.toggle("on",x===b));document.getElementById("t-s").classList.toggle("hide",b.dataset.t!=="s");document.getElementById("t-p").classList.toggle("hide",b.dataset.t!=="p")});
}
</script>
</body>
</html>"###;

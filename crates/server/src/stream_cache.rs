//! One media process owns a private R2 namespace. Only requested encoded ranges are cached.
//! Reservations are persisted before object PUT so restart recovery cannot lose quota accounting.
use crate::{config::Config, AppState};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
const LIMIT: u64 = 10 * 1024 * 1024 * 1024;
// Reserve manifest space inside the global budget, rather than above it.
const MANIFEST_LIMIT:usize=8*1024*1024;
const PAYLOAD_LIMIT:u64=LIMIT-MANIFEST_LIMIT as u64;
const INDEX: &str = "listen-cache-v1/index.json";
#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    bytes: u64,
    last: i64,
    ready: bool,
    #[serde(default)]
    sha: String,
}
#[derive(Default)]
struct State {
    initialized: bool,
    entries: HashMap<String, Entry>,
    leases: HashMap<String, usize>,
    flights: HashMap<String, Weak<Flight>>,
    _lock: Option<std::fs::File>,
}
struct Flight {
    result: Mutex<Option<Option<Arc<Vec<u8>>>>>,
    notify: tokio::sync::Notify,
}
static STATE: OnceLock<Arc<tokio::sync::Mutex<State>>> = OnceLock::new();
fn state() -> Arc<tokio::sync::Mutex<State>> {
    STATE.get_or_init(Default::default).clone()
}
pub(crate) fn config(s: &AppState) -> Option<Config> {
    if !s.config.r2_cache_private_verified {
        return None;
    }
    let mut c = (*s.config).clone();
    c.r2_bucket = s.config.r2_cache_bucket.clone();
    c.r2_access_key=s.config.r2_cache_access_key.clone();
    c.r2_secret_key=s.config.r2_cache_secret_key.clone();
    c.storage_ready().then_some(c)
}
fn url(c: &Config, method: &str, key: &str) -> Result<String> {
    #[cfg(test)]
    if c.r2_account_id=="fixture-cache" && c.supabase_url.starts_with("http://127.0.0.1:"){return Ok(format!("{}/r2/{key}",c.supabase_url));}

    crate::storage::presign(c, method, key, 120)
        .map_err(|_| anyhow::anyhow!("Private cache storage is not configured"))
}
async fn save(s: &AppState, c: &Config, entries: &HashMap<String, Entry>) -> Result<()> {
    let body = serde_json::to_vec(entries)?;
    ensure!(
        body.len() <= MANIFEST_LIMIT,
        "Cache manifest limit exceeded"
    );
    let r = s
        .http
        .put(url(c, "PUT", INDEX)?)
        .body(body)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Cache manifest unavailable"))?;
    ensure!(r.status().is_success(), "Cache manifest update failed");
    Ok(())
}
async fn delete(s: &AppState, c: &Config, key: &str) -> Result<()> {
    let r = s
        .http
        .delete(url(c, "DELETE", key)?)
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Cache eviction unavailable"))?;
    ensure!(
        r.status().is_success() || r.status() == reqwest::StatusCode::NOT_FOUND,
        "Cache eviction failed"
    );
    Ok(())
}
async fn initialize(s: &AppState, c: &Config, state: &mut State) -> Result<()> {
    if state.initialized {
        return Ok(());
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(
            s.config
                .cloud_data_dir
                .join(".listen-cache-coordinator.lock"),
        )?;
    fs2::FileExt::try_lock_exclusive(&lock)
        .context("Another media cache coordinator owns this volume")?;
    let r = s
        .http
        .get(url(c, "GET", INDEX)?)
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Cache manifest unavailable"))?;
    let missing=r.status()==reqwest::StatusCode::NOT_FOUND;
    let mut entries: HashMap<String, Entry> = if missing {
        HashMap::new()
    } else {
        ensure!(r.status().is_success(), "Cache manifest read failed");
        serde_json::from_slice(&crate::sampledrive::bounded_body(r, MANIFEST_LIMIT).await?)?
    };
    ensure!(
        entries.len() <= 25000,
        "Cache manifest has too many entries"
    );
    for (key, e) in &entries {
        ensure!(
            key.starts_with("listen-cache-v1/chunks/")
                && !key.contains("..")
                && e.bytes > 0
                && e.bytes <= 1024 * 1024,
            "Invalid cache manifest entry"
        );
    }
    let pending = entries
        .iter()
        .filter(|(_, e)| !e.ready)
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>();
    let recovered=!pending.is_empty();
    for key in pending {
        ensure!(crate::routes::now()-entries[&key].last>=30000,"Previous cache writer is settling; use source temporarily");
        delete(s, c, &key).await?;
        entries.remove(&key);
    }
    ensure!(
        entries.values().map(|e| e.bytes).sum::<u64>() <= PAYLOAD_LIMIT,
        "Cache exceeds quota; refusing further writes"
    );
    if missing||recovered{save(s, c, &entries).await?;}
    state.entries = entries;
    state._lock = Some(lock);
    state.initialized = true;
    Ok(())
}
pub(crate) async fn warmup(s:&AppState){
    if s.config.owner_pilot && crate::full_stream::v3() { return; }
    let Some(config)=config(s) else{return;};
    let shared=state();let mut state=shared.lock().await;
    if initialize(s,&config,&mut state).await.is_err(){tracing::warn!("Private cache metadata warmup deferred");}
}
pub(crate) struct ReadLease {
    key: String,
    state: Arc<tokio::sync::Mutex<State>>,
}
impl Drop for ReadLease {
    fn drop(&mut self) {
        let key = self.key.clone();
        let state = self.state.clone();
        tokio::spawn(async move {
            let mut state = state.lock().await;
            if let Some(n) = state.leases.get_mut(&key) {
                *n -= 1;
                if *n == 0 {
                    state.leases.remove(&key);
                }
            }
        });
    }
}
pub(crate) struct Leader {
    key: String,
    bytes: u64,
    flight: Arc<Flight>,
    lease: Option<ReadLease>,
    state: Arc<tokio::sync::Mutex<State>>,
    s: AppState,
    c: Config,
    done: bool,
}
impl Drop for Leader {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        *self.flight.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(None);
        self.flight.notify.notify_waiters();
        let key = self.key.clone();
        let state = self.state.clone();
        let s = self.s.clone();
        let c = self.c.clone();
        tokio::spawn(async move {
            let mut state = state.lock().await;
            if delete(&s, &c, &key).await.is_ok() {
                state.entries.remove(&key);
                let _ = save(&s, &c, &state.entries).await;
            }
        });
    }
}
impl Leader {
    pub(crate) async fn finish(mut self, bytes: Vec<u8>) {
        if bytes.len() as u64 != self.bytes {
            return;
        }
        let bytes = Arc::new(bytes);
        *self.flight.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Some(bytes.clone()));
        self.flight.notify.notify_waiters();
        let result = async {
            let r = self
                .s
                .http
                .put(url(&self.c, "PUT", &self.key)?)
                .body(bytes.as_ref().clone())
                .timeout(Duration::from_secs(15))
                .send()
                .await
                .map_err(|_| anyhow::anyhow!("Cache write unavailable"))?;
            ensure!(r.status().is_success(), "Cache write failed");
            let mut state = self.state.lock().await;
            let e = state
                .entries
                .get_mut(&self.key)
                .context("Cache reservation lost")?;
            e.ready = true;
            e.sha = hex::encode(Sha256::digest(bytes.as_slice()));
            save(&self.s, &self.c, &state.entries).await?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if result.is_ok() {
            self.done = true;
        }
        self.lease.take();
    }
}
pub(crate) enum Plan {
    Bypass,
    Hit(Arc<Vec<u8>>, ReadLease),
    Leader(Leader),
    Wait(Waiter),
}
pub(crate) struct Waiter {
    flight: Arc<Flight>,
    lease: ReadLease,
}
impl Waiter {
    pub(crate) async fn read(self) -> Option<(Arc<Vec<u8>>, ReadLease)> {
        loop {
            let notified = self.flight.notify.notified();
            let value = self.flight.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(result) = value {
                return result.map(|bytes| (bytes, self.lease));
            }
            if tokio::time::timeout(Duration::from_secs(30), notified)
                .await
                .is_err()
            {
                return None;
            }
        }
    }
}
fn eviction_candidates(state:&State,incoming:u64,limit:u64)->Result<Vec<String>> {
 let mut used=state.entries.values().map(|e|e.bytes).sum::<u64>();
 let mut candidates=state.entries.iter().filter(|(k,_)|!state.leases.contains_key(*k)).map(|(k,e)|(e.last,k.clone(),e.bytes)).collect::<Vec<_>>();candidates.sort_by_key(|e|e.0);
 let mut result=vec![];
 for (_,key,bytes) in candidates {if used+incoming<=limit&&state.entries.len()-result.len()<24000{break;}used-=bytes;result.push(key);}
 ensure!(used+incoming<=limit&&state.entries.len()-result.len()<24000,"Active cache leases occupy quota");Ok(result)
}
pub(crate) async fn begin(s: &AppState, id: &str, version: &str, start: u64, end: u64) -> Plan {
    static COOLDOWN:std::sync::atomic::AtomicI64=std::sync::atomic::AtomicI64::new(0);
    if COOLDOWN.load(std::sync::atomic::Ordering::Relaxed)>crate::routes::now(){return Plan::Bypass;}
    match begin_inner(s, id, version, start, end).await {
        Ok(p) => p,
        Err(_) => {
            COOLDOWN.store(crate::routes::now()+30000,std::sync::atomic::Ordering::Relaxed);
            tracing::warn!("Private range cache deferred; serving source directly");
            Plan::Bypass
        }
    }
}
async fn begin_inner(s: &AppState, id: &str, version: &str, start: u64, end: u64) -> Result<Plan> {
    let Some(c) = config(s) else {
        return Ok(Plan::Bypass);
    };
    let key = format!(
        "listen-cache-v1/chunks/{}",
        hex::encode(Sha256::digest(
            format!("{id}:{version}:{start}:{end}").as_bytes()
        ))
    );
    let shared = state();
    let mut state = shared.lock().await;
    initialize(s, &c, &mut state).await?;
    state.flights.retain(|_, f| f.strong_count() > 0);
    if let Some(flight) = state.flights.get(&key).and_then(Weak::upgrade) {
        *state.leases.entry(key.clone()).or_default() += 1;
        return Ok(Plan::Wait(Waiter {
            flight,
            lease: ReadLease {
                key,
                state: shared.clone(),
            },
        }));
    }
    if let Some(entry) = state.entries.get_mut(&key).filter(|e| e.ready) {
        entry.last = crate::routes::now();
        let expected = entry.bytes;
        let sha = entry.sha.clone();
        *state.leases.entry(key.clone()).or_default() += 1;
        let lease = ReadLease {
            key: key.clone(),
            state: shared.clone(),
        };
        drop(state);
        let response = s
            .http
            .get(url(&c, "GET", &key)?)
            .header("Range", format!("bytes=0-{}", expected - 1))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("Cache read unavailable"))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            let mut state = shared.lock().await;
            state.entries.remove(&key);
            save(s, &c, &state.entries).await?;
            return Ok(Plan::Bypass);
        }
        ensure!(
            response.status() == reqwest::StatusCode::PARTIAL_CONTENT
                && response.content_length() == Some(expected)
                && response
                    .headers()
                    .get("content-range")
                    .and_then(|v| v.to_str().ok())
                    == Some(format!("bytes 0-{}/{}", expected - 1, expected).as_str()),
            "Cache ignored requested range"
        );
        let bytes = crate::sampledrive::bounded_body(response, 1024 * 1024).await?;
        ensure!(
            bytes.len() as u64 == expected && hex::encode(Sha256::digest(&bytes)) == sha,
            "Cache integrity failure"
        );
        return Ok(Plan::Hit(Arc::new(bytes), lease));
    }
    if state.entries.get(&key).is_some_and(|e| !e.ready) {
        return Ok(Plan::Bypass);
    }
    let bytes = end - start + 1;
    ensure!(bytes <= 1024 * 1024, "Cache range too large");
    for key in eviction_candidates(&state,bytes,PAYLOAD_LIMIT)? {
        delete(s,&c,&key).await?;state.entries.remove(&key);
    }
    state.entries.insert(
        key.clone(),
        Entry {
            bytes,
            last: crate::routes::now(),
            ready: false,
            sha: String::new(),
        },
    );
    if let Err(error)=save(s,&c,&state.entries).await{state.entries.remove(&key);return Err(error);}
    let flight = Arc::new(Flight {
        result: Mutex::new(None),
        notify: Default::default(),
    });
    state.flights.insert(key.clone(), Arc::downgrade(&flight));
    *state.leases.entry(key.clone()).or_default() += 1;
    Ok(Plan::Leader(Leader {
        key: key.clone(),
        bytes,
        flight,
        lease: Some(ReadLease {
            key,
            state: shared.clone(),
        }),
        state: shared.clone(),
        s: s.clone(),
        c,
        done: false,
    }))
}

#[cfg(test)]mod tests{
 use super::*;
 #[tokio::test]async fn private_http_cache_fills_shares_and_reads_verified_ranges(){
 use axum::{body::Bytes,extract::{Path,State as AxState},http::{HeaderMap,StatusCode},response::IntoResponse,routing::get,Router};
 type Objects=Arc<Mutex<HashMap<String,Vec<u8>>>>;
 async fn read(AxState(objects):AxState<Objects>,Path(key):Path<String>,headers:HeaderMap)->axum::response::Response{
 let objects=objects.lock().unwrap_or_else(std::sync::PoisonError::into_inner);let Some(bytes)=objects.get(&key)else{return StatusCode::NOT_FOUND.into_response()};
 if headers.contains_key("range"){return (StatusCode::PARTIAL_CONTENT,[("content-range",format!("bytes 0-{}/{}",bytes.len()-1,bytes.len()))],bytes.clone()).into_response()}
 bytes.clone().into_response()
 }
 async fn write(AxState(objects):AxState<Objects>,Path(key):Path<String>,body:Bytes)->StatusCode{objects.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key,body.to_vec());StatusCode::OK}
 async fn remove(AxState(objects):AxState<Objects>,Path(key):Path<String>)->StatusCode{objects.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key);StatusCode::NO_CONTENT}
 let objects:Objects=Default::default();
 let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let address=listener.local_addr().unwrap();
 let app=Router::new().route("/r2/{*key}",get(read).put(write).delete(remove)).with_state(objects.clone());
 let server=tokio::spawn(async move{axum::serve(listener,app).await.unwrap()});
 let (_dir,mut s)=crate::security_tests::setup().await;
 let mut config=(*s.config).clone();config.r2_account_id="fixture-cache".into();config.supabase_url=format!("http://{address}");config.r2_cache_private_verified=true;s.config=Arc::new(config);
 warmup(&s).await;assert_eq!(objects.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len(),1,"warmup may create only the metadata index");
 let leader=match begin_inner(&s,"cache-http","v1",0,3).await.unwrap(){Plan::Leader(l)=>l,_=>panic!("cold cache must lead")};
 let mut waiters=Vec::new();for _ in 0..10{waiters.push(match begin_inner(&s,"cache-http","v1",0,3).await.unwrap(){Plan::Wait(w)=>w,_=>panic!("concurrent request must share fill")});}
 leader.finish(vec![9,8,7,6]).await;
 for waiter in waiters{let (bytes,lease)=waiter.read().await.unwrap();assert_eq!(bytes.as_ref(),&vec![9,8,7,6]);drop(lease);}
 match begin_inner(&s,"cache-http","v1",0,3).await.unwrap(){Plan::Hit(bytes,_lease)=>assert_eq!(bytes.as_ref(),&vec![9,8,7,6]),_=>panic!("warm cache must hit")}
 let key=objects.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().find(|k|k.contains("/chunks/")).unwrap().clone();objects.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key,vec![0,0,0,0]);
 assert!(begin_inner(&s,"cache-http","v1",0,3).await.is_err(),"corrupt cache must never be served");
 assert!(matches!(begin_inner(&s,"cache-http","v2",0,3).await.unwrap(),Plan::Leader(_)),"new source version must miss");
 server.abort();
 }
 #[test]fn lru_reservations_and_active_leases_obey_exact_quota(){
 assert_eq!(LIMIT,10_u64*1024*1024*1024);assert_eq!(PAYLOAD_LIMIT+MANIFEST_LIMIT as u64,LIMIT);
 let mut s=State::default();
 for (key,last) in [("old",0),("new",1)]{s.entries.insert(key.into(),Entry{bytes:5,last,ready:true,sha:String::new()});}
 assert_eq!(eviction_candidates(&s,1,10).unwrap(),vec!["old"]);
 s.leases.insert("old".into(),1);assert_eq!(eviction_candidates(&s,1,10).unwrap(),vec!["new"]);
 s.leases.insert("new".into(),1);assert!(eviction_candidates(&s,1,10).is_err());
 s.leases.clear();s.entries.get_mut("old").unwrap().ready=false;assert_eq!(eviction_candidates(&s,1,10).unwrap(),vec!["old"]);
 }
 #[tokio::test]async fn followers_receive_shared_bytes_and_cancel_wakes_them(){
 let state=state();let flight=Arc::new(Flight{result:Mutex::new(None),notify:Default::default()});
 let waiter=Waiter{flight:flight.clone(),lease:ReadLease{key:"test-flight".into(),state:state.clone()}};
 let task=tokio::spawn(waiter.read());tokio::task::yield_now().await;
 *flight.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Some(Some(Arc::new(vec![1,2,3])));flight.notify.notify_waiters();
 let (bytes,_lease)=tokio::time::timeout(Duration::from_secs(1),task).await.unwrap().unwrap().unwrap();assert_eq!(bytes.as_ref(),&vec![1,2,3]);
 let flight=Arc::new(Flight{result:Mutex::new(Some(None)),notify:Default::default()});let waiter=Waiter{flight,lease:ReadLease{key:"test-cancel".into(),state}};assert!(waiter.read().await.is_none());
 }
}

pub(crate) async fn status()->serde_json::Value {
    let state=state();let Ok(state)=state.try_lock() else{return serde_json::json!({"state":"busy","limitBytes":LIMIT})};
    serde_json::json!({"initialized":state.initialized,"bytes":state.entries.values().map(|e|e.bytes).sum::<u64>(),"limitBytes":LIMIT,"payloadLimitBytes":PAYLOAD_LIMIT,"manifestReserveBytes":MANIFEST_LIMIT,"entries":state.entries.len(),"leases":state.leases.values().sum::<usize>()})
}

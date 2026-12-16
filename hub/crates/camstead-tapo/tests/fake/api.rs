//! The fake's local API: HTTPS, `POST /` to log in, `POST /stok=<t>/ds`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_tapo::crypto::{Cbc, Hash, nonce, secure};
use camstead_tapo::spake2p::{self, apply_extra_crypt};
use camstead_tapo::tpap;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::{Login, Shared};

/// A logged-in session.
#[derive(Debug, Clone)]
pub enum Session {
    Plain,
    Secure {
        cipher: Cbc,
        seq: i64,
        cnonce: String,
        hashed: String,
    },
    Tpap {
        key: [u8; 16],
        nonce: [u8; 12],
    },
}

/// A login half done.
pub enum Pending {
    Secure {
        cnonce: String,
        nonce: String,
    },
    Tpap {
        device: spake2p::device::Device,
        user_random: Vec<u8>,
        device_random: Vec<u8>,
    },
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pending")
    }
}

const SALT_PREFIX: &str = "$5$rounds=1000$fakecamerasalt";

pub async fn serve(shared: Arc<Shared>, bind: &str) -> (SocketAddr, String) {
    let tcp = TcpListener::bind(bind).await.unwrap();
    let (acceptor, fingerprint) = tls_acceptor();
    let listener = TlsListener::start(tcp, acceptor);
    let addr = listener.addr;
    let app = axum::Router::new().fallback(handle).with_state(shared);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, fingerprint)
}

async fn handle(State(s): State<Arc<Shared>>, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let path = uri.path();
    if path == "/" {
        let Ok(v) = serde_json::from_slice::<Value>(&body) else {
            return (StatusCode::BAD_REQUEST, "not json").into_response();
        };
        return axum::Json(login(&s, &v)).into_response();
    }
    let Some(stok) = path.strip_prefix("/stok=").and_then(|p| p.strip_suffix("/ds")) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let session = s.state.lock().unwrap().sessions.get(stok).cloned();
    let Some(session) = session else {
        return axum::Json(json!({ "error_code": -40401 })).into_response();
    };
    match session {
        Session::Plain => {
            let Ok(v) = serde_json::from_slice::<Value>(&body) else {
                return axum::Json(json!({ "error_code": -40210 })).into_response();
            };
            axum::Json(request(&s, &v)).into_response()
        }
        Session::Secure {
            cipher,
            seq,
            cnonce,
            hashed,
        } => {
            let text = String::from_utf8_lossy(&body).to_string();
            let got_seq: i64 = headers
                .get("Seq")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .unwrap_or(-1);
            let tag = headers.get("Tapo_tag").and_then(|v| v.to_str().ok()).unwrap_or("");
            if got_seq != seq || tag != secure::tag(&hashed, &cnonce, &text, seq) {
                return axum::Json(json!({ "error_code": -40401 })).into_response();
            }
            if let Some(Session::Secure { seq, .. }) = s.state.lock().unwrap().sessions.get_mut(stok) {
                *seq += 1;
            }
            let outer: Value = serde_json::from_str(&text).unwrap_or_default();
            let sealed = outer["params"]["request"]
                .as_str()
                .and_then(|r| B64.decode(r).ok())
                .unwrap_or_default();
            let Some(plain) = cipher.decrypt(&sealed) else {
                return axum::Json(json!({ "error_code": -40401 })).into_response();
            };
            let inner: Value = serde_json::from_slice(&plain).unwrap_or_default();
            let reply = request(&s, &inner);
            let response = B64.encode(cipher.encrypt(reply.to_string().as_bytes()));
            axum::Json(json!({ "error_code": 0, "result": { "response": response } })).into_response()
        }
        Session::Tpap { key, nonce } => {
            let Some((seq, plain)) = tpap::open(&key, &nonce, &body) else {
                return axum::Json(json!({ "error_code": -40421 })).into_response();
            };
            let inner: Value = serde_json::from_slice(&plain).unwrap_or_default();
            let reply = request(&s, &inner);
            tpap::seal(&key, &nonce, seq, reply.to_string().as_bytes()).into_response()
        }
    }
}

fn blocked_reply(secs: u64) -> Value {
    json!({ "error_code": -40404, "result": { "data": { "code": -40404, "time": 5, "max_time": 5, "sec_left": secs } } })
}

fn login(s: &Shared, v: &Value) -> Value {
    let cfg = s.cfg();
    s.state.lock().unwrap().login_requests += 1;
    if let Some(secs) = s.blocked() {
        return blocked_reply(secs);
    }
    let p = &v["params"];
    let hashed = Hash::Sha256.of(&cfg.password);
    match (cfg.login, p["sub_method"].as_str()) {
        (Login::Tpap, Some("discover")) => json!({ "error_code": 0, "result": { "tpap": { "pake": [2], "user_hash_type": 0 } } }),
        (Login::Secure, Some("discover")) => {
            json!({ "error_code": -40413, "result": { "data": { "code": -40413, "encrypt_type": ["3"], "key": "fake-key", "nonce": nonce(10) } } })
        }
        (Login::Plain, Some("discover")) => json!({ "error_code": -40106 }),
        (Login::Tpap, Some("pake_register")) => {
            let mut salt = [0u8; 16];
            rand::fill(&mut salt);
            let mut device_random = [0u8; 32];
            rand::fill(&mut device_random);
            let mut y = [0u8; 32];
            rand::fill(&mut y);
            // The camera keeps the passcode the app's first form makes (MD5).
            let passcode = camstead_tapo::crypto::md5_hex(cfg.password.as_bytes());
            let extra = json!({ "type": "password_shadow", "params": { "passwd_id": 5, "passwd_prefix": SALT_PREFIX } });
            let credential = apply_extra_crypt(&passcode, &extra).unwrap();
            let device = spake2p::device::Device::new(&credential, &salt, 1000, &y);
            let reply = json!({ "error_code": 0, "result": {
                "dev_salt": B64.encode(salt), "dev_share": B64.encode(&device.share), "dev_random": B64.encode(device_random),
                "iterations": 1000, "extra_crypt": extra, "cipher_suites": 1, "encryption": "aes_128_ccm",
            } });
            let user_random = p["user_random"].as_str().and_then(|r| B64.decode(r).ok()).unwrap_or_default();
            s.state.lock().unwrap().pending = Some(Pending::Tpap {
                device,
                user_random,
                device_random: device_random.to_vec(),
            });
            reply
        }
        (Login::Tpap, Some("pake_share")) => {
            s.state.lock().unwrap().password_tries += 1;
            let pending = s.state.lock().unwrap().pending.take();
            let Some(Pending::Tpap {
                device,
                user_random,
                device_random,
            }) = pending
            else {
                return json!({ "error_code": -40210 });
            };
            let share = p["user_share"].as_str().and_then(|r| B64.decode(r).ok()).unwrap_or_default();
            let confirm = p["user_confirm"].as_str().and_then(|r| B64.decode(r).ok()).unwrap_or_default();
            match device.finish(&user_random, &device_random, &share, &confirm) {
                Some((dev_confirm, key, nonce_base)) => {
                    let stok = nonce(16);
                    let mut st = s.state.lock().unwrap();
                    st.failures = 0;
                    st.sessions.insert(stok.clone(), Session::Tpap { key, nonce: nonce_base });
                    json!({ "error_code": 0, "result": { "dev_confirm": B64.encode(dev_confirm), "stok": stok, "start_seq": 7, "expired": 3600 } })
                }
                None => {
                    s.failed();
                    match s.blocked() {
                        Some(secs) => blocked_reply(secs),
                        None => json!({ "error_code": -40418 }),
                    }
                }
            }
        }
        // The old logins on a TPAP camera.
        (Login::Tpap, _) => json!({ "error_code": -40211 }),
        (Login::Secure, _) if p["encrypt_type"] == "3" && p["digest_passwd"].is_null() => {
            let cnonce = p["cnonce"].as_str().unwrap_or("").to_string();
            let n = nonce(10);
            let confirm = secure::device_confirm(&cnonce, &n, &hashed);
            s.state.lock().unwrap().pending = Some(Pending::Secure { cnonce, nonce: n.clone() });
            json!({ "error_code": -40413, "result": { "data": {
                "code": -40413, "encrypt_type": ["3"], "key": "fake-key", "nonce": n, "device_confirm": confirm,
            } } })
        }
        (Login::Secure, _) if p["digest_passwd"].is_string() => {
            s.state.lock().unwrap().password_tries += 1;
            let pending = s.state.lock().unwrap().pending.take();
            let Some(Pending::Secure { cnonce, nonce: n }) = pending else {
                return json!({ "error_code": -40413 });
            };
            if p["digest_passwd"].as_str() != Some(secure::digest_passwd(&hashed, &cnonce, &n).as_str()) {
                s.failed();
                return match s.blocked() {
                    Some(secs) => blocked_reply(secs),
                    None => {
                        json!({ "error_code": -40413, "result": { "data": { "code": -40413, "time": 1, "max_time": 5, "sec_left": 0 } } })
                    }
                };
            }
            let stok = nonce(16);
            let cipher = Cbc::new(
                secure::token("lsk", &cnonce, &n, &hashed),
                secure::token("ivb", &cnonce, &n, &hashed),
            );
            let mut st = s.state.lock().unwrap();
            st.failures = 0;
            st.sessions.insert(
                stok.clone(),
                Session::Secure {
                    cipher,
                    seq: 100,
                    cnonce,
                    hashed,
                },
            );
            json!({ "error_code": 0, "result": { "stok": stok, "user_group": "root", "start_seq": 100 } })
        }
        (Login::Plain, _) if p["hashed"] == true => {
            s.state.lock().unwrap().password_tries += 1;
            if p["password"].as_str() == Some(Hash::Md5.of(&cfg.password).as_str()) {
                let stok = nonce(16);
                let mut st = s.state.lock().unwrap();
                st.failures = 0;
                st.sessions.insert(stok.clone(), Session::Plain);
                json!({ "error_code": 0, "result": { "stok": stok } })
            } else {
                s.failed();
                match s.blocked() {
                    Some(secs) => blocked_reply(secs),
                    None => json!({ "error_code": -40411 }),
                }
            }
        }
        _ => json!({ "error_code": -40210 }),
    }
}

/// A request inside a session: `multipleRequest`, or a single `do`.
fn request(s: &Shared, v: &Value) -> Value {
    if v["method"] == "multipleRequest" {
        let responses: Vec<Value> = v["params"]["requests"]
            .as_array()
            .map(|list| list.iter().map(|r| one(s, "", r)).collect())
            .unwrap_or_default();
        return json!({ "error_code": 0, "result": { "responses": responses } });
    }
    one(s, "", v)
}

fn one(s: &Shared, child: &str, r: &Value) -> Value {
    let method = r["method"].as_str().unwrap_or("");
    let p = &r["params"];
    s.state.lock().unwrap().calls.push((child.to_string(), method.to_string()));
    let Some(cam) = s.camera(child) else {
        return json!({ "method": method, "error_code": -40210 });
    };
    let hub = s.cfg().hub.is_some() && child.is_empty();
    let ok = |result: Value| json!({ "method": method, "result": result, "error_code": 0 });
    let no = |code: i64| json!({ "method": method, "error_code": code });
    match method {
        "controlChild" => {
            let id = p["childControl"]["device_id"].as_str().unwrap_or("");
            if !hub || s.camera(id).is_none() {
                return no(-40210);
            }
            s.woke(id);
            let data = &p["childControl"]["request_data"];
            let response = if data["method"] == "multipleRequest" {
                let list: Vec<Value> = data["params"]["requests"]
                    .as_array()
                    .map(|l| l.iter().map(|x| one(s, id, x)).collect())
                    .unwrap_or_default();
                json!({ "error_code": 0, "result": { "responses": list } })
            } else {
                one(s, id, data)
            };
            ok(json!({ "response_data": response }))
        }
        "getDeviceInfo" => ok(json!({ "device_info": { "basic_info": {
            "device_type": if hub { "SMART.TAPOHUB" } else if cam.doorbell { "SMART.TAPODOORBELL" } else { "SMART.IPCAMERA" },
            "device_model": cam.model, "device_alias": cam.name, "sw_version": "1.2.3 Build 261021 Rel.1n",
            "hw_version": "1.0", "dev_id": cam.id, "mac": "02-00-00-00-00-01",
            "power": if cam.battery { "BATTERY" } else { "WIRED" },
        } } })),
        "getChildDeviceList" if hub => {
            let list: Vec<Value> = s
                .cfg()
                .hub
                .unwrap_or_default()
                .iter()
                .map(|c| {
                    json!({
                        "device_id": c.id, "alias": c.name, "device_model": c.model, "status": "online",
                        "device_type": if c.doorbell { "SMART.TAPODOORBELL" } else { "SMART.IPCAMERA" },
                    })
                })
                .collect();
            ok(json!({ "child_device_list": list, "start_index": 0, "sum": list.len() }))
        }
        "getUserID" => ok(json!({ "user_id": 4242 })),
        "getPresetConfig" if cam.ptz => {
            let list = s.state.lock().unwrap().presets.get(child).cloned().unwrap_or_default();
            ok(json!({ "preset": { "preset": {
                "id": list.iter().map(|(i, _)| i.to_string()).collect::<Vec<_>>(),
                "name": list.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>(),
            } } }))
        }
        "addMotorPostion" if cam.ptz => {
            let name = p["preset"]["set_preset"]["name"].as_str().unwrap_or("").to_string();
            let mut st = s.state.lock().unwrap();
            let list = st.presets.entry(child.to_string()).or_default();
            let id = list.iter().map(|(i, _)| *i).max().unwrap_or(0) + 1;
            list.push((id, name));
            ok(json!({}))
        }
        "deletePreset" if cam.ptz => {
            let ids: Vec<u32> = p["preset"]["remove_preset"]["id"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str()?.parse().ok()).collect())
                .unwrap_or_default();
            let mut st = s.state.lock().unwrap();
            let list = st.presets.entry(child.to_string()).or_default();
            list.retain(|(i, _)| !ids.contains(i));
            ok(json!({}))
        }
        "motorMoveToPreset" if cam.ptz => {
            let id: u32 = p["preset"]["goto_preset"]["id"].as_str().and_then(|x| x.parse().ok()).unwrap_or(0);
            let known = s
                .state
                .lock()
                .unwrap()
                .presets
                .get(child)
                .is_some_and(|l| l.iter().any(|(i, _)| *i == id));
            if known { ok(json!({})) } else { no(-64302) }
        }
        "motorMove" if cam.ptz => {
            if s.state.lock().unwrap().privacy.get(child).copied().unwrap_or(false) {
                return no(-64324);
            }
            let x: i32 = p["motor"]["move"]["x_coord"].as_str().and_then(|v| v.parse().ok()).unwrap_or(0);
            let y: i32 = p["motor"]["move"]["y_coord"].as_str().and_then(|v| v.parse().ok()).unwrap_or(0);
            s.state.lock().unwrap().moves.push((child.to_string(), x, y));
            ok(json!({}))
        }
        "manualCalibrate" if cam.ptz => {
            s.state.lock().unwrap().calibrations += 1;
            ok(json!({}))
        }
        "getLensMaskConfig" => {
            let on = s.state.lock().unwrap().privacy.get(child).copied().unwrap_or(false);
            ok(json!({ "lens_mask": { "lens_mask_info": { "enabled": if on { "on" } else { "off" } } } }))
        }
        "setLensMaskConfig" => {
            let on = p["lens_mask"]["lens_mask_info"]["enabled"] == "on";
            s.state.lock().unwrap().privacy.insert(child.to_string(), on);
            ok(json!({}))
        }
        "getLdc" if cam.light => {
            let on = s.state.lock().unwrap().light.get(child).copied().unwrap_or(false);
            ok(json!({ "image": { "switch": { "ldc": "off", "flip_type": "off", "force_wtl_state": if on { "on" } else { "off" } } } }))
        }
        "setLdc" if cam.light => {
            if let Some(v) = p["image"]["switch"]["force_wtl_state"].as_str() {
                s.state.lock().unwrap().light.insert(child.to_string(), v == "on");
            }
            ok(json!({}))
        }
        "getLastAlarmInfo" if cam.siren => ok(json!({ "msg_alarm": { "chn1_msg_alarm_info": {
            "enabled": "on", "alarm_type": "0", "light_type": "0", "alarm_mode": ["sound", "light"],
        } } })),
        "getAudioConfig" => ok(json!({ "audio_config": {
            "speaker": { "volume": "80" },
            "microphone": { "volume": "70", "encode_type": "G711alaw", "sampling_rate": "8", "mute": "off" },
        } })),
        // The camera's alarm: a flag here, never a sound.
        "" if r["msg_alarm"]["manual_msg_alarm"].is_object() && cam.siren => {
            let on = r["msg_alarm"]["manual_msg_alarm"]["action"] == "start";
            s.state.lock().unwrap().siren.insert(child.to_string(), on);
            json!({ "error_code": 0 })
        }
        "do" if r["msg_alarm"]["manual_msg_alarm"].is_object() && cam.siren => {
            let on = r["msg_alarm"]["manual_msg_alarm"]["action"] == "start";
            s.state.lock().unwrap().siren.insert(child.to_string(), on);
            json!({ "error_code": 0 })
        }
        _ => no(-40210),
    }
}

/// Accepts TCP, then TLS on its own task (as the UniFi fake does).
struct TlsListener {
    rx: mpsc::Receiver<(tokio_rustls::server::TlsStream<TcpStream>, SocketAddr)>,
    addr: SocketAddr,
}

impl TlsListener {
    fn start(tcp: TcpListener, acceptor: tokio_rustls::TlsAcceptor) -> Self {
        let addr = tcp.local_addr().unwrap();
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            loop {
                let Ok((stream, peer)) = tcp.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let acceptor = acceptor.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    if let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(5), acceptor.accept(stream)).await {
                        let _ = tx.send((tls, peer)).await;
                    }
                });
            }
        });
        Self { rx, addr }
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(c) => c,
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.addr)
    }
}

fn tls_acceptor() -> (tokio_rustls::TlsAcceptor, String) {
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    let ck = rcgen::generate_simple_self_signed(vec!["tapo.local".to_string(), "127.0.0.1".to_string()]).unwrap();
    let der = ck.cert.der().clone();
    let fingerprint = camstead_tapo::tls::fingerprint(der.as_ref());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .unwrap();
    (tokio_rustls::TlsAcceptor::from(Arc::new(config)), fingerprint)
}

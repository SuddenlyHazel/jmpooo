use std::{cell::RefCell, rc::Rc};

use iroh::SecretKey;
use iroh_webrtc_transport::browser::{
    BrowserDialOptions, BrowserWebRtcConnection, BrowserWebRtcNode, BrowserWebRtcNodeConfig,
    BrowserWebRtcStream,
};
use jmpooo_common::{
    encode_host_request, try_decode_host_response, HostRequest, HostResponse, HOSTS_ALPN,
};
use sha2::{Digest, Sha256};
use yew::platform::spawn_local;
use yew::prelude::*;

use crate::components::{
    ActionBar, ActionBarAction, AuthSecret, SettingsPage, TopBar, WebAuthnPanel,
};

const HOST_ENDPOINT_ID: &str = env!("JMPOOO_HOST_ID");

#[derive(Clone, PartialEq)]
enum AppView {
    Main,
    Settings,
}

#[derive(Clone, PartialEq)]
enum NodeStatus {
    Pending(String),
    Ready {
        endpoint: String,
        identity: &'static str,
    },
    Failed(String),
}

#[derive(Clone)]
struct HostSession {
    _connection: BrowserWebRtcConnection,
    stream: BrowserWebRtcStream,
    read_buffer: Rc<RefCell<Vec<u8>>>,
}

impl std::fmt::Display for NodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NodeStatus::Pending(message) => write!(f, "{message}"),
            NodeStatus::Ready { endpoint, identity } => {
                write!(f, "{identity} node ready: {endpoint}")
            }
            NodeStatus::Failed(error) => write!(f, "node error: {error}"),
        }
    }
}

fn secret_key_from_auth_secret(secret: &AuthSecret) -> SecretKey {
    let mut hasher = Sha256::new();
    hasher.update(b"jmpooo:iroh-webrtc-node-secret:v1");
    hasher.update(secret.expose());
    let bytes: [u8; 32] = hasher.finalize().into();
    SecretKey::from_bytes(&bytes)
}

async fn spawn_node(secret_key: SecretKey) -> Result<BrowserWebRtcNode, String> {
    BrowserWebRtcNode::builder(BrowserWebRtcNodeConfig::default(), secret_key)
        .spawn()
        .await
        .map_err(|err| format!("{err:?}"))
}

fn js_error_to_string(err: wasm_bindgen::JsValue) -> String {
    err.as_string().unwrap_or_else(|| format!("{err:?}"))
}

async fn open_host_session(node: BrowserWebRtcNode) -> Result<HostSession, String> {
    let connection = node
        .dial(
            HOST_ENDPOINT_ID,
            HOSTS_ALPN,
            BrowserDialOptions::webrtc_only(),
        )
        .await
        .map_err(js_error_to_string)?;
    let stream = connection.open_bi().await.map_err(js_error_to_string)?;
    Ok(HostSession {
        _connection: connection,
        stream,
        read_buffer: Rc::new(RefCell::new(Vec::new())),
    })
}

async fn send_host_request(session: HostSession, request: HostRequest) -> Result<(), String> {
    let request = encode_host_request(&request)?;
    session
        .stream
        .send_all(&request)
        .await
        .map_err(js_error_to_string)
}

async fn read_host_responses(
    session: HostSession,
    connected_hosts: UseStateHandle<Vec<String>>,
    host_status: UseStateHandle<String>,
    host_session: Rc<RefCell<Option<HostSession>>>,
) -> Result<(), String> {
    loop {
        if let Some(response) = try_decode_host_response(&mut session.read_buffer.borrow_mut())? {
            match response {
                HostResponse::ConnectedHosts(hosts) => {
                    connected_hosts.set(hosts);
                    host_status.set("connected hosts updated".into());
                }
                HostResponse::Error(error) => {
                    host_status.set(format!("error: {error}"));
                }
                HostResponse::Ping(nonce) => {
                    send_host_request(session.clone(), HostRequest::Pong(nonce)).await?;
                }
            };
            continue;
        }

        let chunk = session
            .stream
            .read_chunk()
            .await
            .map_err(js_error_to_string);
        let chunk = match chunk {
            Ok(Some(chunk)) => chunk,
            Ok(None) => {
                *host_session.borrow_mut() = None;
                host_status.set("native host stream closed".into());
                return Ok(());
            }
            Err(error) => {
                *host_session.borrow_mut() = None;
                host_status.set(format!("error: {error}"));
                return Err(error);
            }
        };
        session.read_buffer.borrow_mut().extend_from_slice(&chunk);
    }
}

fn connect_host_session(
    node: BrowserWebRtcNode,
    host_session: Rc<RefCell<Option<HostSession>>>,
    connected_hosts: UseStateHandle<Vec<String>>,
    host_status: UseStateHandle<String>,
) {
    host_status.set(format!("connecting to native host {HOST_ENDPOINT_ID}"));
    spawn_local(async move {
        match open_host_session(node).await {
            Ok(session) => {
                *host_session.borrow_mut() = Some(session.clone());
                let reader_connected_hosts = connected_hosts;
                let reader_host_status = host_status.clone();
                let reader_host_session = host_session.clone();
                spawn_local(async move {
                    let _ = read_host_responses(
                        session.clone(),
                        reader_connected_hosts,
                        reader_host_status,
                        reader_host_session,
                    )
                    .await;
                });
                request_connected_hosts(host_session, host_status);
            }
            Err(error) => {
                *host_session.borrow_mut() = None;
                host_status.set(format!("error: {error}"));
            }
        }
    });
}

fn request_connected_hosts(
    host_session: Rc<RefCell<Option<HostSession>>>,
    host_status: UseStateHandle<String>,
) {
    let Some(session) = host_session.borrow().clone() else {
        host_status.set("native host stream is not connected".into());
        return;
    };

    host_status.set("requesting connected hosts".into());
    spawn_local(async move {
        match send_host_request(session, HostRequest::ListConnectedHosts).await {
            Ok(()) => host_status.set("connected hosts requested".into()),
            Err(error) => {
                *host_session.borrow_mut() = None;
                host_status.set(format!("error: {error}"));
            }
        }
    });
}

#[component]
pub fn App() -> Html {
    let status = use_state(|| NodeStatus::Pending("initializing guest WebRTC node".into()));
    let node = use_state(|| None::<BrowserWebRtcNode>);
    let login_open = use_state(|| false);
    let view = use_state(|| AppView::Main);
    let auth_revision = use_state(|| 0_u64);
    let connected_hosts = use_state(Vec::<String>::new);
    let host_status = use_state(|| "idle".to_owned());
    let host_session = use_mut_ref(|| None::<HostSession>);

    use_effect_with((), {
        let status = status.clone();
        let node = node.clone();
        let cleanup_node = node.clone();
        let connected_hosts = connected_hosts.clone();
        let host_status = host_status.clone();
        let host_session = host_session.clone();

        move |_| {
            status.set(NodeStatus::Pending("initializing guest WebRTC node".into()));
            spawn_local(async move {
                let result = spawn_node(SecretKey::generate()).await;

                match result {
                    Ok(n) => {
                        let endpoint = n.endpoint_id().to_string();
                        status.set(NodeStatus::Ready {
                            endpoint,
                            identity: "guest",
                        });
                        node.set(Some(n.clone()));
                        connect_host_session(n, host_session, connected_hosts, host_status);
                    }
                    Err(err) => {
                        status.set(NodeStatus::Failed(err));
                        node.set(None);
                    }
                }
            });

            move || {
                if let Some(node) = (*cleanup_node).clone() {
                    spawn_local(async move {
                        let _ = node.close("app closed").await;
                    });
                }
            }
        }
    });

    let on_auth_secret = {
        let status = status.clone();
        let node = node.clone();
        let login_open = login_open.clone();
        let auth_revision = auth_revision.clone();
        let connected_hosts = connected_hosts.clone();
        let host_status = host_status.clone();
        let host_session = host_session.clone();

        Callback::from(move |secret: AuthSecret| {
            let status = status.clone();
            let node = node.clone();
            let login_open = login_open.clone();
            let auth_revision = auth_revision.clone();
            let connected_hosts = connected_hosts.clone();
            let host_status = host_status.clone();
            let host_session = host_session.clone();
            let previous_node = (*node).clone();
            let secret_key = secret_key_from_auth_secret(&secret);
            drop(secret);

            status.set(NodeStatus::Pending(
                "replacing guest node with authenticated WebRTC node".into(),
            ));
            login_open.set(false);
            spawn_local(async move {
                if let Some(previous_node) = previous_node {
                    *host_session.borrow_mut() = None;
                    let _ = previous_node
                        .close("authenticated node replacing guest")
                        .await;
                }

                match spawn_node(secret_key).await {
                    Ok(next_node) => {
                        let endpoint = next_node.endpoint_id().to_string();
                        status.set(NodeStatus::Ready {
                            endpoint,
                            identity: "authenticated",
                        });
                        node.set(Some(next_node.clone()));
                        auth_revision.set((*auth_revision).saturating_add(1));
                        connect_host_session(next_node, host_session, connected_hosts, host_status);
                    }
                    Err(err) => {
                        status.set(NodeStatus::Failed(err));
                        node.set(None);
                    }
                }
            });
        })
    };

    let open_login = {
        let login_open = login_open.clone();
        Callback::from(move |_| login_open.set(true))
    };
    let close_login = {
        let login_open = login_open.clone();
        Callback::from(move |_| login_open.set(false))
    };
    let open_settings = {
        let view = view.clone();
        Callback::from(move |_| view.set(AppView::Settings))
    };
    let endpoint_text = match &*status {
        NodeStatus::Ready { endpoint, .. } => endpoint.clone(),
        NodeStatus::Pending(_) => "starting...".into(),
        NodeStatus::Failed(_) => "not available".into(),
    };
    let authenticated = matches!(
        &*status,
        NodeStatus::Ready {
            identity: "authenticated",
            ..
        }
    );
    let actions = match &*view {
        AppView::Main => {
            let host_session = host_session.clone();
            let host_status = host_status.clone();
            vec![ActionBarAction {
                label: "List Connected Hosts".into(),
                onclick: Callback::from(move |_| {
                    request_connected_hosts(host_session.clone(), host_status.clone());
                }),
            }]
        }
        AppView::Settings => Vec::new(),
    };

    html! {
        <div class="app-shell">
            <TopBar
                on_login={open_login}
                on_settings={open_settings}
                endpoint={endpoint_text}
                authenticated={authenticated}
            />

            <div class="app-shell__body">
                <ActionBar actions={actions} />

                <main class="app-shell__main">
                    if *view == AppView::Settings {
                        <SettingsPage auth_revision={*auth_revision} />
                    } else {
                        <section class="content-section">
                            <h1>{"Main Content"}</h1>
                            <p>{format!("Native host endpoint: {HOST_ENDPOINT_ID}")}</p>
                            <p>{(*host_status).clone()}</p>
                            if connected_hosts.is_empty() {
                                <p>{"No connected hosts loaded."}</p>
                            } else {
                                <ul>
                                    {for connected_hosts.iter().map(|host| html! {
                                        <li>{host}</li>
                                    })}
                                </ul>
                            }
                        </section>
                    }
                </main>
            </div>

            if *login_open {
                <div class="auth-modal" role="dialog" aria-modal="true" aria-labelledby="auth-modal-title">
                    <div class="auth-modal__backdrop" onclick={close_login.clone()}></div>
                    <section class="auth-modal__panel">
                        <header class="auth-modal__header">
                            <h2 id="auth-modal-title">{"Login"}</h2>
                            <button
                                type="button"
                                class="auth-modal__close"
                                aria-label="Close login"
                                onclick={close_login}
                            >
                                {"X"}
                            </button>
                        </header>
                        <WebAuthnPanel on_secret={on_auth_secret} />
                    </section>
                </div>
            }
            </div>
    }
}

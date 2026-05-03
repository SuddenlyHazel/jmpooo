#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use iroh::SecretKey;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use iroh_webrtc_transport::browser::{BrowserWebRtcNode, BrowserWebRtcNodeConfig};
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use sha2::{Digest, Sha256};
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use yew::platform::spawn_local;
use yew::prelude::*;

use crate::components::{
    ActionBar, ActionBarAction, AuthSecret, SettingsPage, TopBar, WebAuthnPanel,
};

#[derive(Clone, PartialEq)]
enum AppView {
    Main,
    Settings,
}

fn actions_for_view(view: &AppView) -> Vec<ActionBarAction> {
    match view {
        AppView::Main => ["New Item", "Upload", "Export"]
            .into_iter()
            .map(|label| ActionBarAction {
                label: label.into(),
                onclick: Callback::from(|_| ()),
            })
            .collect(),
        AppView::Settings => Vec::new(),
    }
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
#[derive(Clone, PartialEq)]
enum NodeStatus {
    Pending(String),
    Ready {
        endpoint: String,
        identity: &'static str,
    },
    Failed(String),
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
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

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn secret_key_from_auth_secret(secret: &AuthSecret) -> SecretKey {
    let mut hasher = Sha256::new();
    hasher.update(b"jmpooo:iroh-webrtc-node-secret:v1");
    hasher.update(secret.expose());
    let bytes: [u8; 32] = hasher.finalize().into();
    SecretKey::from_bytes(&bytes)
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
async fn spawn_node(secret_key: SecretKey) -> Result<BrowserWebRtcNode, String> {
    BrowserWebRtcNode::builder(BrowserWebRtcNodeConfig::default(), secret_key)
        .spawn()
        .await
        .map_err(|err| format!("{err:?}"))
}

#[component]
pub fn App() -> Html {
    #[cfg(all(target_family = "wasm", target_os = "unknown"))]
    {
        let status = use_state(|| NodeStatus::Pending("initializing guest WebRTC node".into()));
        let node = use_state(|| None::<BrowserWebRtcNode>);
        let login_open = use_state(|| false);
        let view = use_state(|| AppView::Main);
        let auth_revision = use_state(|| 0_u64);

        use_effect_with((), {
            let status = status.clone();
            let node = node.clone();
            let cleanup_node = node.clone();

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
                            node.set(Some(n));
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

            Callback::from(move |secret: AuthSecret| {
                let status = status.clone();
                let node = node.clone();
                let login_open = login_open.clone();
                let auth_revision = auth_revision.clone();
                let previous_node = (*node).clone();
                let secret_key = secret_key_from_auth_secret(&secret);
                drop(secret);

                status.set(NodeStatus::Pending(
                    "replacing guest node with authenticated WebRTC node".into(),
                ));
                login_open.set(false);
                spawn_local(async move {
                    if let Some(previous_node) = previous_node {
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
                            node.set(Some(next_node));
                            auth_revision.set((*auth_revision).saturating_add(1));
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
        let actions = actions_for_view(&view);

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

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    {
        let login_open = use_state(|| false);
        let view = use_state(|| AppView::Main);
        let auth_revision = use_state(|| 0_u64);
        let open_login = {
            let login_open = login_open.clone();
            Callback::from(move |_| login_open.set(true))
        };
        let close_login = {
            let login_open = login_open.clone();
            Callback::from(move |_| login_open.set(false))
        };
        let ignore_auth_secret = Callback::from(|secret: AuthSecret| {
            let _ = secret.expose().len();
        });
        let open_settings = {
            let view = view.clone();
            Callback::from(move |_| view.set(AppView::Settings))
        };
        let actions = actions_for_view(&view);

        html! {
            <div class="app-shell">
                <TopBar
                    on_login={open_login}
                    on_settings={open_settings}
                    endpoint={"not available"}
                    authenticated={false}
                />

                <div class="app-shell__body">
                    <ActionBar actions={actions} />

                    <main class="app-shell__main">
                        if *view == AppView::Settings {
                            <SettingsPage auth_revision={*auth_revision} />
                        } else {
                            <section class="content-section">
                                <h1>{"Main Content"}</h1>
                                <p>{"Run this app in a browser target to initialize the WebRTC node."}</p>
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
                            <WebAuthnPanel on_secret={ignore_auth_secret} />
                        </section>
                    </div>
                }
            </div>
        }
    }
}

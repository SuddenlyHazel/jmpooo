use std::collections::HashMap;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use js_sys::{Array, Function, Object, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::window;
use yew::platform::spawn_local;
use yew::prelude::*;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::components::settings::record_authenticated_username;

const RP_NAME: &str = "jmp.ooo";
const CRED_TYPE: &str = "public-key";
const KEY_ALG_ES256: i32 = -7;
const KEY_ALG_RS256: i32 = -257;
const TIMEOUT_MS: u32 = 60_000;
const PRF_SALT_BYTES: usize = 32;
const STORAGE_PREFIX: &str = "jmpooo:webauthn:";

#[derive(Clone, PartialEq)]
enum WebAuthnState {
    Ready(String),
    Busy(String),
    Error(String),
}

impl std::fmt::Display for WebAuthnState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebAuthnState::Ready(message) => write!(f, "{message}"),
            WebAuthnState::Busy(message) => write!(f, "Working: {message}"),
            WebAuthnState::Error(message) => write!(f, "Error: {message}"),
        }
    }
}

#[derive(Clone)]
struct StoredCredential {
    raw_id: String,
    prf_salt: String,
}

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct AuthSecret {
    bytes: Vec<u8>,
}

impl AuthSecret {
    pub fn expose(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Properties, PartialEq)]
pub struct WebAuthnPanelProps {
    #[prop_or_default]
    pub on_secret: Callback<AuthSecret>,
}

fn js_error(message: impl Into<String>) -> String {
    message.into()
}

fn js_value_to_string(err: JsValue) -> String {
    err.as_string()
        .or_else(|| {
            Reflect::get(&err, &JsValue::from_str("message"))
                .ok()
                .and_then(|value| value.as_string())
        })
        .unwrap_or_else(|| format!("{err:?}"))
}

fn encode_base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decode_base64url(value: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(value.as_bytes())
        .map_err(|err| js_error(format!("failed to decode base64url bytes: {err}")))
}

fn random_bytes(len: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0u8; len];
    window()
        .ok_or_else(|| js_error("window unavailable"))?
        .crypto()
        .map_err(js_value_to_string)?
        .get_random_values_with_u8_array(&mut bytes)
        .map_err(js_value_to_string)?;
    Ok(bytes)
}

fn to_array_buffer(bytes: &[u8]) -> JsValue {
    let typed_array = Uint8Array::new_with_length(bytes.len() as u32);
    typed_array.copy_from(bytes);
    typed_array.buffer().into()
}

fn set_bytes_field(target: &Object, key: &str, bytes: &[u8]) -> Result<(), String> {
    Reflect::set(target, &JsValue::from_str(key), &to_array_buffer(bytes))
        .map_err(js_value_to_string)?;
    Ok(())
}

fn set_string_field(target: &Object, key: &str, value: &str) -> Result<(), String> {
    Reflect::set(target, &JsValue::from_str(key), &JsValue::from_str(value))
        .map_err(js_value_to_string)?;
    Ok(())
}

fn set_number_field(target: &Object, key: &str, value: u32) {
    let _ = Reflect::set(
        target,
        &JsValue::from_str(key),
        &JsValue::from_f64(f64::from(value)),
    );
}

fn set_prf_eval_extension(target: &Object, salt: &[u8]) -> Result<(), String> {
    let eval = Object::new();
    let prf = Object::new();
    let extensions = Object::new();

    set_bytes_field(&eval, "first", salt)?;
    Reflect::set(&prf, &JsValue::from_str("eval"), &eval).map_err(js_value_to_string)?;
    Reflect::set(&extensions, &JsValue::from_str("prf"), &prf).map_err(js_value_to_string)?;
    Reflect::set(target, &JsValue::from_str("extensions"), &extensions)
        .map_err(js_value_to_string)?;
    Ok(())
}

fn set_prf_eval_by_credential_extension(
    target: &Object,
    credential_id: &str,
    salt: &[u8],
) -> Result<(), String> {
    let eval = Object::new();
    let eval_by_credential = Object::new();
    let prf = Object::new();
    let extensions = Object::new();

    set_bytes_field(&eval, "first", salt)?;
    Reflect::set(
        &eval_by_credential,
        &JsValue::from_str(credential_id),
        &eval,
    )
    .map_err(js_value_to_string)?;
    Reflect::set(
        &prf,
        &JsValue::from_str("evalByCredential"),
        &eval_by_credential,
    )
    .map_err(js_value_to_string)?;
    Reflect::set(&extensions, &JsValue::from_str("prf"), &prf).map_err(js_value_to_string)?;
    Reflect::set(target, &JsValue::from_str("extensions"), &extensions)
        .map_err(js_value_to_string)?;
    Ok(())
}

fn credential_id_as_u8_array_buffer(value: &str) -> Result<JsValue, String> {
    decode_base64url(value).map(|bytes| to_array_buffer(&bytes))
}

fn build_registration_options(
    username: &str,
    prf_salt: &[u8],
) -> Result<web_sys::CredentialCreationOptions, String> {
    let challenge = random_bytes(32)?;
    let user_id = random_bytes(16)?;

    let rp = Object::new();
    let _ = set_string_field(&rp, "name", RP_NAME);

    let user = Object::new();
    let _ = set_bytes_field(&user, "id", &user_id);
    let _ = set_string_field(&user, "name", username);
    let _ = set_string_field(&user, "displayName", username);

    let params = Array::new();
    let append_alg = |alg: i32| -> Result<(), String> {
        let param = Object::new();
        let _ = set_string_field(&param, "type", CRED_TYPE)?;
        let _ = Reflect::set(
            &param,
            &JsValue::from_str("alg"),
            &JsValue::from_f64(f64::from(alg)),
        )
        .map_err(js_value_to_string)?;
        params.push(&param);
        Ok(())
    };
    append_alg(KEY_ALG_ES256)?;
    append_alg(KEY_ALG_RS256)?;

    let pub_key = Object::new();
    let _ = set_bytes_field(&pub_key, "challenge", &challenge);
    let _ = Reflect::set(&pub_key, &JsValue::from_str("rp"), &rp);
    let _ = Reflect::set(&pub_key, &JsValue::from_str("user"), &user);
    let _ = Reflect::set(&pub_key, &JsValue::from_str("pubKeyCredParams"), &params);
    set_number_field(&pub_key, "timeout", TIMEOUT_MS);
    let _ = set_string_field(&pub_key, "attestation", "none");
    let selection = Object::new();
    let _ = set_string_field(&selection, "userVerification", "preferred");
    let _ = Reflect::set(
        &pub_key,
        &JsValue::from_str("authenticatorSelection"),
        &selection,
    );
    set_prf_eval_extension(&pub_key, prf_salt)?;
    let options = Object::new();
    let _ = Reflect::set(&options, &JsValue::from_str("publicKey"), &pub_key);
    Ok(options.unchecked_into::<web_sys::CredentialCreationOptions>())
}

fn build_auth_options(
    allow_raw_id: &str,
    prf_salt: &[u8],
) -> Result<web_sys::CredentialRequestOptions, String> {
    let challenge = random_bytes(32)?;

    let allow_credentials = Array::new();
    let descriptor = Object::new();
    let descriptor_id = credential_id_as_u8_array_buffer(allow_raw_id)?;
    let _ = Reflect::set(&descriptor, &JsValue::from_str("id"), &descriptor_id);
    let _ = set_string_field(&descriptor, "type", CRED_TYPE);
    allow_credentials.push(&descriptor);

    let pub_key = Object::new();
    let _ = set_bytes_field(&pub_key, "challenge", &challenge);
    let _ = Reflect::set(
        &pub_key,
        &JsValue::from_str("allowCredentials"),
        &allow_credentials,
    );
    set_prf_eval_by_credential_extension(&pub_key, allow_raw_id, prf_salt)?;
    let _ = set_string_field(&pub_key, "userVerification", "preferred");
    set_number_field(&pub_key, "timeout", TIMEOUT_MS);
    let options = Object::new();
    let _ = Reflect::set(&options, &JsValue::from_str("publicKey"), &pub_key);
    Ok(options.unchecked_into::<web_sys::CredentialRequestOptions>())
}

fn js_field_bytes(value: &JsValue) -> Result<Vec<u8>, String> {
    if value.is_null() || value.is_undefined() {
        return Err(js_error("missing extension field bytes"));
    }

    if let Ok(array_buffer) = value.clone().dyn_into::<js_sys::ArrayBuffer>() {
        let view = Uint8Array::new(&array_buffer);
        let mut bytes = vec![0u8; view.length() as usize];
        view.copy_to(&mut bytes);
        return Ok(bytes);
    }

    if let Ok(uint8_array) = value.clone().dyn_into::<Uint8Array>() {
        let mut bytes = vec![0u8; uint8_array.length() as usize];
        uint8_array.copy_to(&mut bytes);
        return Ok(bytes);
    }

    Err(js_error(
        "unexpected bytes shape for WebAuthn extension result",
    ))
}

fn get_client_extension_results(credential: &JsValue) -> Result<JsValue, String> {
    let method = Reflect::get(credential, &JsValue::from_str("getClientExtensionResults"))
        .map_err(js_value_to_string)?;
    if !method.is_function() {
        return Err(js_error(
            "WebAuthn credential has no getClientExtensionResults",
        ));
    }
    let function: Function = method
        .dyn_into()
        .map_err(|_| js_error("invalid getClientExtensionResults method"))?;
    function.call0(credential).map_err(js_value_to_string)
}

fn prf_extension_enabled(credential: &JsValue) -> Result<bool, String> {
    let extension_results = get_client_extension_results(credential)?;
    let prf =
        Reflect::get(&extension_results, &JsValue::from_str("prf")).map_err(js_value_to_string)?;
    if prf.is_undefined() || prf.is_null() {
        return Err(js_error(
            "WebAuthn PRF extension was not returned by the browser",
        ));
    }

    let enabled = Reflect::get(&prf, &JsValue::from_str("enabled"))
        .map_err(js_value_to_string)?
        .as_bool()
        .unwrap_or(false);
    Ok(enabled)
}

fn require_prf_output(credential: &JsValue) -> Result<Vec<u8>, String> {
    let extension_results = get_client_extension_results(credential)?;
    let prf =
        Reflect::get(&extension_results, &JsValue::from_str("prf")).map_err(js_value_to_string)?;
    if prf.is_undefined() || prf.is_null() {
        return Err(js_error(
            "WebAuthn PRF extension was not returned by the browser",
        ));
    }

    let results = Reflect::get(&prf, &JsValue::from_str("results")).map_err(js_value_to_string)?;
    if results.is_undefined() || results.is_null() {
        return Err(js_error("WebAuthn PRF results missing"));
    }

    let first = Reflect::get(&results, &JsValue::from_str("first")).map_err(js_value_to_string)?;
    let secret = js_field_bytes(&first)?;
    if secret.is_empty() {
        return Err(js_error("WebAuthn PRF first result was empty"));
    }

    Ok(secret)
}

fn storage_key(username: &str) -> String {
    format!("{STORAGE_PREFIX}{username}")
}

fn local_storage() -> Result<web_sys::Storage, String> {
    window()
        .ok_or_else(|| js_error("window unavailable"))?
        .local_storage()
        .map_err(js_value_to_string)?
        .ok_or_else(|| js_error("localStorage unavailable"))
}

fn save_credential(username: &str, record: &StoredCredential) -> Result<(), String> {
    local_storage()?
        .set_item(
            &storage_key(username),
            &format!("{}.{}", record.raw_id, record.prf_salt),
        )
        .map_err(js_value_to_string)
}

fn load_credential(username: &str) -> Result<Option<StoredCredential>, String> {
    let Some(value) = local_storage()?
        .get_item(&storage_key(username))
        .map_err(js_value_to_string)?
    else {
        return Ok(None);
    };

    let Some((raw_id, prf_salt)) = value.split_once('.') else {
        return Err(js_error("stored credential record is malformed"));
    };

    Ok(Some(StoredCredential {
        raw_id: raw_id.to_string(),
        prf_salt: prf_salt.to_string(),
    }))
}

async fn register_credential(username: &str) -> Result<StoredCredential, String> {
    let creds = window()
        .and_then(|window| Some(window.navigator().credentials()))
        .ok_or_else(|| js_error("navigator.credentials unavailable"))?;

    let mut prf_salt = random_bytes(PRF_SALT_BYTES)?;
    let options = build_registration_options(username, &prf_salt)?;
    let created = JsFuture::from(
        creds
            .create_with_options(&options)
            .map_err(js_value_to_string)?,
    )
    .await
    .map_err(js_value_to_string)?;

    let _ = prf_extension_enabled(&created);

    let raw_id = encode_base64url(&js_field_bytes(
        &Reflect::get(&created, &JsValue::from_str("rawId")).map_err(js_value_to_string)?,
    )?);
    let record = StoredCredential {
        raw_id,
        prf_salt: encode_base64url(&prf_salt),
    };
    prf_salt.zeroize();
    save_credential(username, &record)?;
    Ok(record)
}

async fn authenticate_credential(record: &StoredCredential) -> Result<AuthSecret, String> {
    let creds = window()
        .and_then(|window| Some(window.navigator().credentials()))
        .ok_or_else(|| js_error("navigator.credentials unavailable"))?;
    let mut prf_salt = decode_base64url(&record.prf_salt)?;
    let options = build_auth_options(&record.raw_id, &prf_salt)?;
    prf_salt.zeroize();
    let assertion = JsFuture::from(
        creds
            .get_with_options(&options)
            .map_err(js_value_to_string)?,
    )
    .await
    .map_err(js_value_to_string)?;

    let asserted_raw_id = encode_base64url(&js_field_bytes(
        &Reflect::get(&assertion, &JsValue::from_str("rawId")).map_err(js_value_to_string)?,
    )?);
    if asserted_raw_id != record.raw_id {
        return Err(js_error(
            "asserted credential does not match registered credential for this username",
        ));
    }

    Ok(AuthSecret {
        bytes: require_prf_output(&assertion)?,
    })
}

#[component]
pub fn WebAuthnPanel(props: &WebAuthnPanelProps) -> Html {
    let state = use_state(|| {
        WebAuthnState::Ready("Register a username then authenticate with WebAuthn PRF.".into())
    });
    let username = use_state(String::new);
    let secrets: UseStateHandle<HashMap<String, StoredCredential>> = use_state(HashMap::new);

    let on_username_input = {
        let username = username.clone();
        Callback::from(move |event: InputEvent| {
            let input: web_sys::HtmlInputElement = event.target_unchecked_into();
            username.set(input.value());
        })
    };

    let on_register = {
        let state = state.clone();
        let username = username.clone();
        let secrets = secrets.clone();

        Callback::from(move |_| {
            if username.trim().is_empty() {
                state.set(WebAuthnState::Error(
                    "Enter a username before registration.".into(),
                ));
                return;
            }

            let username = username.trim().to_string();
            let state = state.clone();
            let secrets = secrets.clone();
            state.set(WebAuthnState::Busy(
                "creating passkey credential with PRF".into(),
            ));
            spawn_local(async move {
                match register_credential(&username).await {
                    Ok(record) => {
                        let mut next = (*secrets).clone();
                        next.insert(username.clone(), record);
                        secrets.set(next);
                        state.set(WebAuthnState::Ready(format!(
                            "Credential registered for {username} with PRF support."
                        )));
                    }
                    Err(err) => {
                        state.set(WebAuthnState::Error(err));
                    }
                }
            });
        })
    };

    let on_auth = {
        let state = state.clone();
        let username = username.clone();
        let secrets = secrets.clone();
        let on_secret = props.on_secret.clone();

        Callback::from(move |_| {
            if username.trim().is_empty() {
                state.set(WebAuthnState::Error(
                    "Enter a username before authentication.".into(),
                ));
                return;
            }

            let username = username.trim().to_string();
            state.set(WebAuthnState::Busy("authenticating with PRF".into()));
            let state = state.clone();
            let secrets = secrets.clone();
            let on_secret = on_secret.clone();
            spawn_local(async move {
                let record = match (*secrets).get(&username).cloned() {
                    Some(record) => Ok(record),
                    None => load_credential(&username).and_then(|record| {
                        record.ok_or_else(|| {
                            js_error(format!("No registered credential found for {username}"))
                        })
                    }),
                };
                let record = match record {
                    Ok(record) => record,
                    Err(err) => {
                        state.set(WebAuthnState::Error(err));
                        return;
                    }
                };

                match authenticate_credential(&record).await {
                    Ok(secret) => match record_authenticated_username(&username).await {
                        Ok(()) => {
                            on_secret.emit(secret);
                            state.set(WebAuthnState::Ready(format!(
                                "Authenticated {username} with WebAuthn PRF."
                            )));
                        }
                        Err(err) => {
                            state.set(WebAuthnState::Error(err));
                        }
                    },
                    Err(err) => {
                        state.set(WebAuthnState::Error(err));
                    }
                }
            });
        })
    };

    html! {
        <section class="webauthn-panel">
            <h2>{"WebAuthn"}</h2>
            <p>{format!("{}", &*state)}</p>
            <label class="webauthn-panel__label" for="webauthn-username">
                {"Username"}
            </label>
            <input
                id="webauthn-username"
                class="webauthn-panel__input"
                type="text"
                placeholder="Enter username"
                value={(*username).clone()}
                oninput={on_username_input}
            />
            <div class="webauthn-panel__actions">
                <button
                    type="button"
                    class="webauthn-panel__action"
                    onclick={on_register}
                    disabled={matches!(*state, WebAuthnState::Busy(_))}
                >
                    {"Register Credentials"}
                </button>
                <button
                    type="button"
                    class="webauthn-panel__action"
                    onclick={on_auth}
                    disabled={matches!(*state, WebAuthnState::Busy(_))}
                >
                    {"Authenticate"}
                </button>
            </div>
        </section>
    }
}

use indexed_db_futures::database::Database;
use indexed_db_futures::prelude::*;
use indexed_db_futures::transaction::TransactionMode;
use yew::platform::spawn_local;
use yew::prelude::*;

use crate::components::use_on_change;

const DB_NAME: &str = "jmpooo";
const DB_VERSION: u8 = 2;
const AUTHED_USERS_STORE: &str = "authenticated_users";

async fn open_preferences_db() -> Result<Database, String> {
    Database::open(DB_NAME)
        .with_version(DB_VERSION)
        .with_on_upgrade_needed(|_, db| {
            if !db
                .object_store_names()
                .any(|name| name == AUTHED_USERS_STORE)
            {
                db.create_object_store(AUTHED_USERS_STORE).build()?;
            }
            Ok(())
        })
        .await
        .map_err(|err| err.to_string())
}

pub async fn record_authenticated_username(username: &str) -> Result<(), String> {
    let username = username.trim();
    if username.is_empty() {
        return Ok(());
    }

    let db = open_preferences_db().await?;
    let tx = db
        .transaction(AUTHED_USERS_STORE)
        .with_mode(TransactionMode::Readwrite)
        .build()
        .map_err(|err| err.to_string())?;
    let store = tx
        .object_store(AUTHED_USERS_STORE)
        .map_err(|err| err.to_string())?;
    store
        .put(username.to_string())
        .with_key(username.to_string())
        .primitive()
        .map_err(|err| err.to_string())?
        .await
        .map_err(|err| err.to_string())?;
    tx.commit().await.map_err(|err| err.to_string())
}

async fn load_authenticated_usernames() -> Result<Vec<String>, String> {
    let db = open_preferences_db().await?;
    let tx = db
        .transaction(AUTHED_USERS_STORE)
        .build()
        .map_err(|err| err.to_string())?;
    let store = tx
        .object_store(AUTHED_USERS_STORE)
        .map_err(|err| err.to_string())?;
    let usernames = store
        .get_all::<String>()
        .primitive()
        .map_err(|err| err.to_string())?
        .await
        .map_err(|err| err.to_string())?;
    tx.commit().await.map_err(|err| err.to_string())?;

    let mut usernames = usernames
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| err.to_string())?;
    usernames.sort();
    usernames.dedup();
    Ok(usernames)
}

fn refresh_authenticated_usernames(usernames: UseStateHandle<Vec<String>>) {
    spawn_local(async move {
        let loaded_usernames = load_authenticated_usernames().await;

        match loaded_usernames {
            Ok(next) => usernames.set(next),
            Err(_) => usernames.set(Vec::new()),
        }
    });
}

#[derive(Properties, PartialEq)]
pub struct SettingsPageProps {
    pub auth_revision: u64,
}

#[component]
pub fn SettingsPage(props: &SettingsPageProps) -> Html {
    let authenticated_usernames = use_state(Vec::<String>::new);

    use_effect_with((), {
        let authenticated_usernames = authenticated_usernames.clone();
        move |_| {
            refresh_authenticated_usernames(authenticated_usernames);
            || ()
        }
    });

    use_on_change(props.auth_revision, {
        let authenticated_usernames = authenticated_usernames.clone();

        Callback::from(move |_| {
            refresh_authenticated_usernames(authenticated_usernames.clone());
        })
    });

    html! {
        <section class="settings-page">
            <section class="settings-page__section">
                <h2>{"Authenticated usernames"}</h2>
                if authenticated_usernames.is_empty() {
                    <p class="settings-page__empty">{"No authenticated usernames yet."}</p>
                } else {
                    <ul class="settings-page__user-list">
                        {for authenticated_usernames.iter().map(|username| html! {
                            <li>{username}</li>
                        })}
                    </ul>
                }
            </section>
        </section>
    }
}

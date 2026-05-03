use yew::prelude::*;

#[derive(Properties, PartialEq)]
pub struct TopBarProps {
    pub on_login: Callback<MouseEvent>,
    pub on_settings: Callback<MouseEvent>,
    pub endpoint: String,
    pub authenticated: bool,
}

#[component]
pub fn TopBar(props: &TopBarProps) -> Html {
    html! {
        <header class="app-shell__topbar">
            <div class="topbar__row">
                <a href="/" class="brand">{"jmp.ooo"}</a>
                <nav class="topbar__actions" aria-label="Primary">
                    <ul class="nav__list">
                        <li><a href="#">{"Overview"}</a></li>
                        <li><a href="#">{"Reports"}</a></li>
                        <li>
                            <button type="button" onclick={props.on_settings.clone()}>
                                {"Settings"}
                            </button>
                        </li>
                        <li>
                            <button
                                type="button"
                                class={classes!(props.authenticated.then_some("topbar__login--authed"))}
                                onclick={props.on_login.clone()}
                            >
                                {if props.authenticated { "Authed" } else { "Login" }}
                            </button>
                        </li>
                    </ul>
                </nav>
            </div>
            <div class="topbar__endpoint" aria-live="polite">
                <span>{props.endpoint.clone()}</span>
            </div>
        </header>
    }
}

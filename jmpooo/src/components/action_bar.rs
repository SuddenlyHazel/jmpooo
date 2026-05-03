use yew::prelude::*;

#[derive(Clone, PartialEq)]
pub struct ActionBarAction {
    pub label: AttrValue,
    pub onclick: Callback<MouseEvent>,
}

#[derive(Properties, PartialEq)]
pub struct ActionBarProps {
    pub actions: Vec<ActionBarAction>,
}

#[component]
pub fn ActionBar(props: &ActionBarProps) -> Html {
    html! {
        <aside class="app-shell__action-bar">
            <h2>{"Actions"}</h2>
            <nav class="action-bar__menu" aria-label="Quick actions">
                <ul class="action-bar__list">
                    {for props.actions.iter().map(|action| html! {
                        <li>
                            <button type="button" onclick={action.onclick.clone()}>
                                {action.label.clone()}
                            </button>
                        </li>
                    })}
                </ul>
            </nav>
        </aside>
    }
}

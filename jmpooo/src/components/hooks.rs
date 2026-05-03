use yew::prelude::*;

#[hook]
pub fn use_on_change<T>(value: T, callback: Callback<T>)
where
    T: Clone + PartialEq + 'static,
{
    let previous = use_mut_ref(|| value.clone());

    use_effect_with(value, move |current| {
        let changed = {
            let mut previous = previous.borrow_mut();
            if *previous == *current {
                false
            } else {
                *previous = current.clone();
                true
            }
        };

        if changed {
            callback.emit(current.clone());
        }

        || ()
    });
}

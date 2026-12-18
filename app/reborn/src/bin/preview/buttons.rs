//! Customize > Buttons fixtures of the preview renderer (Beta 9.3.29).
use super::Setup;
use reborn_core::{AppModel, Screen};

/// Beta 9.3.29: Customize > Buttons, the player drawn per layer, a button's page, a picker.
pub fn cases(at: fn(Screen, &str) -> AppModel) -> Vec<(&'static str, AppModel, Setup)> {
    let home = at(Screen::Home, "");
    let at = |filter: &str| at(Screen::Customize, filter);
    let focus = |n: usize, active: &'static str| -> Setup {
        Box::new(move |_, m| {
            if !active.is_empty() {
                m.settings.buttons.active = active.into();
            }
            m.navigation.focus = n;
        })
    };
    vec![
        // A session saved on the older Wheel & Buttons page, and its Haptics picker.
        ("51g-customize-wheel", at("wheel"), focus(0, "")),
        ("51h-customize-picker", at("choose:haptics"), focus(1, "")),
        ("51k-buttons", at("buttons"), focus(3, "one_hand")),
        ("51l-buttons-menus", at("buttons:menus"), focus(1, "")),
        (
            "51m-buttons-screen-off",
            at("buttons:screen_off"),
            focus(4, "one_hand"),
        ),
        (
            "51n-buttons-wheel",
            at("buttons:now_playing"),
            focus(5, "wheel_seeks"),
        ),
        (
            "51o-buttons-control",
            at("buttons:menus:next"),
            focus(0, ""),
        ),
        (
            "51p-buttons-pick",
            at("buttons:now_playing:select:hold"),
            focus(3, ""),
        ),
        (
            "51q-buttons-layouts",
            at("buttons:layouts"),
            focus(1, "pocket"),
        ),
        // Voice Search: the switch with the model on the player, mid-download, the question that
        // comes first without a model, and the list of unsure answers.
        (
            "51s-voice-search",
            at("buttons"),
            Box::new(|_, m| {
                m.settings.voice_search = true;
                m.voice.model_present = true;
                m.navigation.focus = 4;
            }),
        ),
        (
            "51t-voice-download",
            at("buttons"),
            Box::new(|_, m| {
                m.voice.downloading = Some(37);
                m.navigation.focus = 4;
            }),
        ),
        (
            "51u-voice-model-question",
            at("buttons"),
            Box::new(|_, m| {
                m.voice.program_missing = true;
                m.navigation.focus = 4;
                m.navigation.modal = Some(reborn_core::Modal::Confirm(
                    reborn_core::ConfirmAction::VoiceModel,
                ));
                m.navigation.modal_focus = 1;
            }),
        ),
        (
            "51v-voice-choices",
            home.clone(),
            Box::new(|_, m| {
                let choice = |title: &str, detail: &str| reborn_core::voice::Choice {
                    title: title.into(),
                    detail: detail.into(),
                };
                m.voice.choices = vec![
                    choice("Hollow Bones", "Album \u{b7} Alpha Foxes"),
                    choice("Hollow Bones", "Alpha Foxes"),
                    choice("Hollow Bones", "Delta Rain"),
                    choice("Alpha Foxes", "All songs"),
                ];
                m.navigation.modal = Some(reborn_core::Modal::VoiceChoices);
            }),
        ),
        // The Quick Menu while another layout is in use: Buttons, Use Default.
        (
            "51r-quick-buttons",
            home,
            Box::new(|_, m| {
                m.settings.buttons.active = "pocket".into();
                m.navigation.modal = Some(reborn_core::Modal::QuickMenu);
                m.navigation.modal_focus = 4;
            }),
        ),
    ]
}

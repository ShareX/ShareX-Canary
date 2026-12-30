//! The disable-upload check, shared by the app and the command-line tools (which must not link the UI).

use sharex_l10n::{main as m, tr};

/// Refusal message when uploads are disabled: the system policy wins, then the user setting.
pub fn disabled_upload_message_for(
    system_disabled: bool,
    setting_disabled: bool,
) -> Option<&'static str> {
    if system_disabled {
        Some(tr(m::YourSystemAdminDisabledTheUploadFeature))
    } else if setting_disabled {
        Some(tr(
            m::ThisFeatureWillNotWorkWhenDisableUploadOptionIsEnabled,
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::disabled_upload_message_for;

    #[test]
    fn upload_refusal_checks_policy_before_setting() {
        assert_eq!(disabled_upload_message_for(false, false), None);
        let policy =
            disabled_upload_message_for(true, false).expect("the system policy disables uploads");
        let both = disabled_upload_message_for(true, true)
            .expect("the policy and the setting disable uploads");
        let setting =
            disabled_upload_message_for(false, true).expect("the setting disables uploads");
        assert_eq!(
            policy, both,
            "the system policy message takes precedence over the user setting"
        );
        assert_ne!(
            policy, setting,
            "the policy and the setting have distinct messages"
        );
    }
}

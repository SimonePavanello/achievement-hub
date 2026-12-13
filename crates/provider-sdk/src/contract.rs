//! Invariants every provider descriptor and every adapter response must satisfy.
//!
//! The registry checks descriptors at startup. Adapter tests run [`check_achievements_snapshot`]
//! on every fixture, which turns the rules of `docs/PROVIDER_INTEGRATION.md` into executable
//! checks: unlocks refer to known achievements, timestamps are not in the future, and a field is
//! `Unsupported` exactly when the descriptor lacks the matching capability.

use std::collections::HashSet;
use std::fmt;

use ah_domain::{Field, UnlockVariant};
use chrono::{DateTime, TimeDelta, Utc};

use crate::capability::Capability;
use crate::descriptor::{IntegrationStatus, ProviderDescriptor};
use crate::model::{GameAchievementsSnapshot, ProviderGameSummary};

/// Clock skew tolerated before an unlock time counts as "in the future".
const CLOCK_SKEW: TimeDelta = TimeDelta::minutes(5);

/// One broken rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractViolation {
    /// Stable rule identifier, for example `snapshot.unlock_in_future`.
    pub rule: &'static str,
    pub detail: String,
}

impl fmt::Display for ContractViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.detail)
    }
}

fn violation(rule: &'static str, detail: impl Into<String>) -> ContractViolation {
    ContractViolation {
        rule,
        detail: detail.into(),
    }
}

/// Checks a provider descriptor.
pub fn check_descriptor(descriptor: &ProviderDescriptor) -> Vec<ContractViolation> {
    let mut violations = Vec::new();
    let id = &descriptor.id;

    if descriptor.display_name.trim().is_empty() {
        violations.push(violation(
            "descriptor.display_name",
            format!("{id}: empty name"),
        ));
    }
    if descriptor.summary.trim().is_empty() {
        violations.push(violation(
            "descriptor.summary",
            format!("{id}: empty summary"),
        ));
    }

    if descriptor.status == IntegrationStatus::Unavailable {
        if descriptor
            .unavailable_reason
            .as_deref()
            .is_none_or(|reason| reason.trim().is_empty())
        {
            violations.push(violation(
                "descriptor.unavailable_reason_required",
                format!("{id}: an unavailable provider must explain why"),
            ));
        }
        if !descriptor.capabilities.is_empty()
            || !descriptor.auth_methods.is_empty()
            || !descriptor.metrics.is_empty()
            || !descriptor.instance_settings.is_empty()
            || !descriptor.link_form.is_empty()
        {
            violations.push(violation(
                "descriptor.unavailable_declares_nothing",
                format!("{id}: an unavailable provider declares no capabilities, auth methods, metrics, settings or link form"),
            ));
        }
    } else {
        if descriptor.unavailable_reason.is_some() {
            violations.push(violation(
                "descriptor.reason_only_when_unavailable",
                format!("{id}: unavailable_reason is only for unavailable providers"),
            ));
        }
        if descriptor.auth_methods.is_empty() {
            violations.push(violation(
                "descriptor.auth_method_required",
                format!("{id}: at least one way to link an account is required"),
            ));
        }
        if !descriptor.supports(Capability::AchievementSchema) {
            violations.push(violation(
                "descriptor.achievement_schema_required",
                format!("{id}: an achievement provider must supply achievement definitions"),
            ));
        }
        let integrated = matches!(
            descriptor.status,
            IntegrationStatus::Available | IntegrationStatus::InDevelopment
        );
        let redirects = descriptor.links_by_redirect();
        if integrated && !redirects && descriptor.link_form.is_empty() {
            violations.push(violation(
                "descriptor.link_form_required",
                format!(
                    "{id}: a provider linked without a sign-in redirect must declare its link form"
                ),
            ));
        }
        if redirects && !descriptor.link_form.is_empty() {
            violations.push(violation(
                "descriptor.single_link_method",
                format!("{id}: a provider is linked either by a sign-in redirect or by a form"),
            ));
        }
    }

    let mut field_names = HashSet::new();
    for field in &descriptor.link_form {
        let name = field.name.as_str();
        let valid_name = name.len() <= 32
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !valid_name {
            violations.push(violation(
                "descriptor.link_field_name",
                format!("{id}: link field {name:?} must use a-z, 0-9 and _ (at most 32)"),
            ));
        }
        if field.label.trim().is_empty() {
            violations.push(violation(
                "descriptor.link_field_label",
                format!("{id}: link field {name} has no label"),
            ));
        }
        if !field_names.insert(name) {
            violations.push(violation(
                "descriptor.duplicate_link_field",
                format!("{id}: link field {name} listed twice"),
            ));
        }
    }
    if !descriptor.link_form.is_empty() && !descriptor.link_form.iter().any(|field| field.required)
    {
        violations.push(violation(
            "descriptor.link_form_required_field",
            format!("{id}: a link form needs at least one required field"),
        ));
    }

    let mut auth_methods = HashSet::new();
    for method in &descriptor.auth_methods {
        if !auth_methods.insert(method) {
            violations.push(violation(
                "descriptor.duplicate_auth_method",
                format!("{id}: {method:?} listed twice"),
            ));
        }
    }

    let mut metric_kinds = HashSet::new();
    for metric in &descriptor.metrics {
        if metric.kind.provider() != id {
            violations.push(violation(
                "descriptor.metric_namespace",
                format!("{id}: metric {} belongs to another provider", metric.kind),
            ));
        }
        if metric.label.trim().is_empty() {
            violations.push(violation(
                "descriptor.metric_label",
                format!("{id}: metric {} has no label", metric.kind),
            ));
        }
        if !metric_kinds.insert(&metric.kind) {
            violations.push(violation(
                "descriptor.duplicate_metric",
                format!("{id}: metric {} listed twice", metric.kind),
            ));
        }
    }

    let has_points = descriptor.supports(Capability::AchievementPoints);
    if has_points && descriptor.metrics.is_empty() {
        violations.push(violation(
            "descriptor.points_need_metric",
            format!("{id}: AchievementPoints requires at least one metric"),
        ));
    }
    if !has_points && !descriptor.metrics.is_empty() {
        violations.push(violation(
            "descriptor.metric_needs_points",
            format!("{id}: metrics require the AchievementPoints capability"),
        ));
    }

    for dependent in [
        Capability::UnlockTimestamps,
        Capability::HardcoreMode,
        Capability::RecentUnlocks,
        Capability::CompletionAwards,
    ] {
        if descriptor.supports(dependent) && !descriptor.supports(Capability::AchievementProgress) {
            violations.push(violation(
                "descriptor.progress_required",
                format!("{id}: {dependent:?} requires AchievementProgress"),
            ));
        }
    }

    let mut setting_keys = HashSet::new();
    for setting in &descriptor.instance_settings {
        let key = setting.key.as_str();
        let valid_key = key.starts_with(|c: char| c.is_ascii_uppercase())
            && key
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !valid_key {
            violations.push(violation(
                "descriptor.setting_key",
                format!(
                    "{id}: setting {key:?} must look like an environment variable (A-Z, 0-9, _)"
                ),
            ));
        }
        if setting.description.trim().is_empty() {
            violations.push(violation(
                "descriptor.setting_description",
                format!("{id}: setting {key} has no description"),
            ));
        }
        if !setting_keys.insert(key) {
            violations.push(violation(
                "descriptor.duplicate_setting",
                format!("{id}: setting {key} listed twice"),
            ));
        }
    }

    for url in [&descriptor.documentation_url, &descriptor.terms_url]
        .into_iter()
        .flatten()
    {
        if !url.starts_with("https://") {
            violations.push(violation(
                "descriptor.https_urls",
                format!("{id}: {url} must use https"),
            ));
        }
    }

    violations
}

/// Checks one library entry returned by an adapter against its descriptor.
pub fn check_game_summary(
    descriptor: &ProviderDescriptor,
    summary: &ProviderGameSummary,
) -> Vec<ContractViolation> {
    let mut violations = Vec::new();
    let id = &summary.game.external_id;
    let playtime = descriptor.supports(Capability::Playtime);
    // Some providers report playtime per game instead (see the snapshot).
    check_optional_field(
        &mut violations,
        id,
        "playtime_minutes",
        &summary.playtime_minutes,
        playtime,
    );
    check_field(
        &mut violations,
        id,
        "last_played_at",
        &summary.last_played_at,
        playtime,
    );
    check_field(
        &mut violations,
        id,
        "completion_award",
        &summary.completion_award,
        descriptor.supports(Capability::CompletionAwards),
    );
    violations
}

/// Checks one game snapshot returned by an adapter against its descriptor.
///
/// `now` is passed in so tests are deterministic.
pub fn check_achievements_snapshot(
    descriptor: &ProviderDescriptor,
    snapshot: &GameAchievementsSnapshot,
    now: DateTime<Utc>,
) -> Vec<ContractViolation> {
    let mut violations = Vec::new();
    let supports = |capability| descriptor.supports(capability);

    let mut achievement_ids = HashSet::new();
    for achievement in &snapshot.achievements {
        let id = &achievement.id;
        if !achievement_ids.insert(id) {
            violations.push(violation(
                "snapshot.duplicate_achievement",
                format!("achievement {id} appears twice"),
            ));
        }

        check_field(&mut violations, id, "name", &achievement.name, true);
        check_field(
            &mut violations,
            id,
            "description",
            &achievement.description,
            true,
        );
        check_field(&mut violations, id, "icon_url", &achievement.icon_url, true);
        check_field(
            &mut violations,
            id,
            "locked_icon_url",
            &achievement.locked_icon_url,
            true,
        );
        check_field(&mut violations, id, "category", &achievement.category, true);
        check_field(
            &mut violations,
            id,
            "display_order",
            &achievement.display_order,
            true,
        );
        check_field(
            &mut violations,
            id,
            "is_secret",
            &achievement.is_secret,
            supports(Capability::HiddenAchievements),
        );
        check_field(
            &mut violations,
            id,
            "score",
            &achievement.score,
            supports(Capability::AchievementPoints),
        );
        check_field(
            &mut violations,
            id,
            "trophy_grade",
            &achievement.trophy_grade,
            supports(Capability::TrophyGrades),
        );
        check_field(
            &mut violations,
            id,
            "global_unlock_rate",
            &achievement.global_unlock_rate,
            supports(Capability::GlobalRarity),
        );

        if let Field::Available(score) = &achievement.score {
            if !descriptor
                .metrics
                .iter()
                .any(|metric| &metric.kind == score.kind())
            {
                violations.push(violation(
                    "snapshot.undeclared_metric",
                    format!(
                        "achievement {id} uses metric {} not declared by the provider",
                        score.kind()
                    ),
                ));
            }
        }
    }

    check_optional_field(
        &mut violations,
        &snapshot.game.external_id,
        "playtime_minutes",
        &snapshot.playtime_minutes,
        supports(Capability::Playtime),
    );

    if !snapshot.unlocks.is_empty() && !supports(Capability::AchievementProgress) {
        violations.push(violation(
            "snapshot.unlocks_need_progress",
            "unlocks returned without the AchievementProgress capability",
        ));
    }

    let mut seen_unlocks = HashSet::new();
    for unlock in &snapshot.unlocks {
        let id = &unlock.achievement;
        if !achievement_ids.contains(id) {
            violations.push(violation(
                "snapshot.unlock_of_unknown_achievement",
                format!("unlock refers to unknown achievement {id}"),
            ));
        }
        if !seen_unlocks.insert((id, unlock.variant)) {
            violations.push(violation(
                "snapshot.duplicate_unlock",
                format!("achievement {id} unlocked twice as {:?}", unlock.variant),
            ));
        }
        if unlock.variant == UnlockVariant::Hardcore && !supports(Capability::HardcoreMode) {
            violations.push(violation(
                "snapshot.hardcore_needs_capability",
                format!("hardcore unlock of {id} without the HardcoreMode capability"),
            ));
        }
        check_field(
            &mut violations,
            id,
            "unlocked_at",
            &unlock.unlocked_at,
            supports(Capability::UnlockTimestamps),
        );
        if let Field::Available(at) = unlock.unlocked_at {
            if at > now + CLOCK_SKEW {
                violations.push(violation(
                    "snapshot.unlock_in_future",
                    format!("achievement {id} unlocked at {at}, after {now}"),
                ));
            }
        }
    }

    violations
}

fn check_field<T>(
    violations: &mut Vec<ContractViolation>,
    owner: &impl fmt::Display,
    name: &str,
    field: &Field<T>,
    supported: bool,
) {
    match field {
        Field::NotSynced => violations.push(violation(
            "snapshot.not_synced_from_adapter",
            format!("{owner}.{name}: adapters never return NotSynced"),
        )),
        Field::Unsupported if supported => violations.push(violation(
            "snapshot.supported_field_marked_unsupported",
            format!("{owner}.{name}: the provider supports this field; use Unavailable when there is no value"),
        )),
        Field::Available(_) | Field::Unavailable if !supported => violations.push(violation(
            "snapshot.unsupported_field_has_state",
            format!("{owner}.{name}: the provider does not declare this capability, so the field must be Unsupported"),
        )),
        _ => {}
    }
}

/// Like [`check_field`], for a value a provider may report in another response: `Unsupported`
/// is allowed even with the capability, but a value is not allowed without it.
fn check_optional_field<T>(
    violations: &mut Vec<ContractViolation>,
    owner: &impl fmt::Display,
    name: &str,
    field: &Field<T>,
    supported: bool,
) {
    if matches!(field, Field::Unsupported) {
        return;
    }
    check_field(violations, owner, name, field, supported);
}

#[cfg(test)]
mod tests {
    use ah_domain::{ProviderId, Score, ScoreKind};
    use chrono::TimeZone;

    use super::*;
    use crate::descriptor::AuthMethod;
    use crate::model::{
        ExternalAchievementId, ExternalGameId, LinkField, ProviderAchievement, ProviderGameRef,
        ProviderUnlock,
    };

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 9, 12, 0, 0).unwrap()
    }

    fn retro_like() -> ProviderDescriptor {
        let id = ProviderId::new("example").unwrap();
        ProviderDescriptor::new(
            id.clone(),
            "Example",
            IntegrationStatus::InDevelopment,
            "Test provider.",
        )
        .with_auth_methods([AuthMethod::PublicProfile])
        .with_link_field(LinkField::text("username", "Username"))
        .with_capabilities([
            Capability::AchievementSchema,
            Capability::AchievementProgress,
            Capability::UnlockTimestamps,
            Capability::AchievementPoints,
            Capability::HardcoreMode,
        ])
        .with_metric(ScoreKind::new(id, "points").unwrap(), "Points")
    }

    fn achievement(id: &str, descriptor: &ProviderDescriptor) -> ProviderAchievement {
        ProviderAchievement {
            id: ExternalAchievementId::new(id).unwrap(),
            name: Field::Available(format!("Achievement {id}")),
            description: Field::Unavailable,
            icon_url: Field::Unavailable,
            locked_icon_url: Field::Unavailable,
            is_secret: Field::Unsupported,
            score: Field::Available(Score::new(descriptor.metrics[0].kind.clone(), 10)),
            trophy_grade: Field::Unsupported,
            category: Field::Unavailable,
            global_unlock_rate: Field::Unsupported,
            display_order: Field::Available(1),
            metadata: serde_json::Value::Null,
        }
    }

    fn unlock(id: &str, variant: UnlockVariant, at: DateTime<Utc>) -> ProviderUnlock {
        ProviderUnlock {
            achievement: ExternalAchievementId::new(id).unwrap(),
            variant,
            unlocked_at: Field::Available(at),
        }
    }

    fn snapshot(descriptor: &ProviderDescriptor) -> GameAchievementsSnapshot {
        GameAchievementsSnapshot {
            game: ProviderGameRef {
                external_id: ExternalGameId::new("1").unwrap(),
            },
            achievements: vec![achievement("a", descriptor), achievement("b", descriptor)],
            unlocks: vec![
                unlock("a", UnlockVariant::Standard, now() - TimeDelta::days(1)),
                unlock("a", UnlockVariant::Hardcore, now() - TimeDelta::days(1)),
            ],
            playtime_minutes: Field::Unsupported,
        }
    }

    fn rules(violations: &[ContractViolation]) -> Vec<&'static str> {
        violations.iter().map(|violation| violation.rule).collect()
    }

    #[test]
    fn a_consistent_descriptor_and_snapshot_pass() {
        let descriptor = retro_like();
        assert_eq!(check_descriptor(&descriptor), vec![]);
        assert_eq!(
            check_achievements_snapshot(&descriptor, &snapshot(&descriptor), now()),
            vec![]
        );
    }

    #[test]
    fn unavailable_providers_must_explain_and_declare_nothing() {
        let id = ProviderId::new("closed").unwrap();
        let missing_reason = ProviderDescriptor::new(
            id.clone(),
            "Closed",
            IntegrationStatus::Unavailable,
            "No API.",
        );
        assert_eq!(
            rules(&check_descriptor(&missing_reason)),
            vec!["descriptor.unavailable_reason_required"]
        );

        let declares_capabilities = missing_reason
            .with_unavailable_reason("No public API.")
            .with_capabilities([Capability::Profile]);
        assert_eq!(
            rules(&check_descriptor(&declares_capabilities)),
            vec!["descriptor.unavailable_declares_nothing"]
        );
    }

    #[test]
    fn integrated_providers_need_auth_and_achievements() {
        let descriptor = ProviderDescriptor::new(
            ProviderId::new("bare").unwrap(),
            "Bare",
            IntegrationStatus::Planned,
            "Missing everything.",
        )
        .with_unavailable_reason("not applicable");
        assert_eq!(
            rules(&check_descriptor(&descriptor)),
            vec![
                "descriptor.reason_only_when_unavailable",
                "descriptor.auth_method_required",
                "descriptor.achievement_schema_required",
            ]
        );
    }

    #[test]
    fn library_entries_follow_playtime_and_award_capabilities() {
        use ah_domain::{AwardKind, CompletionAward};

        let summary = |playtime: Field<u64>, award: Field<CompletionAward>| ProviderGameSummary {
            game: ProviderGameRef {
                external_id: ExternalGameId::new("1").unwrap(),
            },
            title: "Game".into(),
            platform: Field::Unavailable,
            icon_url: Field::Unavailable,
            cover_url: Field::Unavailable,
            playtime_minutes: playtime,
            last_played_at: Field::Unavailable,
            achievements_total: Field::Unavailable,
            achievements_unlocked: Field::Unavailable,
            completion_award: award,
        };
        let award = Field::Available(CompletionAward {
            kind: AwardKind::Mastered,
            awarded_at: None,
        });
        let with_both = retro_like().with_capabilities([
            Capability::AchievementSchema,
            Capability::AchievementProgress,
            Capability::AchievementPoints,
            Capability::Playtime,
            Capability::CompletionAwards,
        ]);
        assert_eq!(
            check_game_summary(&with_both, &summary(Field::Unsupported, award.clone())),
            vec![],
            "playtime may come with the achievements instead"
        );
        assert_eq!(
            rules(&check_game_summary(
                &with_both,
                &summary(Field::Available(5), Field::Unsupported)
            )),
            vec!["snapshot.supported_field_marked_unsupported"]
        );
        // retro_like() declares neither playtime nor awards.
        assert_eq!(
            rules(&check_game_summary(
                &retro_like(),
                &summary(Field::Available(5), award)
            )),
            vec![
                "snapshot.unsupported_field_has_state",
                "snapshot.unsupported_field_has_state",
                "snapshot.unsupported_field_has_state",
            ]
        );

        let mut snapshot = snapshot(&retro_like());
        snapshot.playtime_minutes = Field::Available(5);
        assert_eq!(
            rules(&check_achievements_snapshot(
                &retro_like(),
                &snapshot,
                now()
            )),
            vec!["snapshot.unsupported_field_has_state"]
        );
    }

    #[test]
    fn form_linked_providers_declare_a_valid_form() {
        let mut no_form = retro_like();
        no_form.link_form.clear();
        assert_eq!(
            rules(&check_descriptor(&no_form)),
            vec!["descriptor.link_form_required"]
        );

        let both = retro_like().with_auth_methods([AuthMethod::OpenId2]);
        assert_eq!(
            rules(&check_descriptor(&both)),
            vec!["descriptor.single_link_method"]
        );

        let mut invalid = retro_like()
            .with_link_field(LinkField::text("username", "Again"))
            .with_link_field(LinkField::secret("Api-Key", " ").optional());
        assert_eq!(
            rules(&check_descriptor(&invalid)),
            vec![
                "descriptor.duplicate_link_field",
                "descriptor.link_field_name",
                "descriptor.link_field_label",
            ]
        );

        invalid.link_form = vec![LinkField::secret("api_key", "Key").optional()];
        assert_eq!(
            rules(&check_descriptor(&invalid)),
            vec!["descriptor.link_form_required_field"]
        );
    }

    #[test]
    fn instance_settings_look_like_environment_variables() {
        let descriptor = retro_like()
            .with_secret_setting("EXAMPLE_API_KEY", "The instance API key.")
            .with_secret_setting("lower_case", "Bad key.")
            .with_secret_setting("EXAMPLE_API_KEY", " ");
        assert_eq!(
            rules(&check_descriptor(&descriptor)),
            vec![
                "descriptor.setting_key",
                "descriptor.setting_description",
                "descriptor.duplicate_setting",
            ]
        );

        let unavailable = ProviderDescriptor::new(
            ProviderId::new("closed").unwrap(),
            "Closed",
            IntegrationStatus::Unavailable,
            "No API.",
        )
        .with_unavailable_reason("No public API.")
        .with_secret_setting("CLOSED_KEY", "Never used.");
        assert_eq!(
            rules(&check_descriptor(&unavailable)),
            vec!["descriptor.unavailable_declares_nothing"]
        );
    }

    #[test]
    fn metrics_must_belong_to_the_provider_and_need_points() {
        let other = ScoreKind::new(ProviderId::new("xbox").unwrap(), "gamerscore").unwrap();
        let descriptor = ProviderDescriptor::new(
            ProviderId::new("example").unwrap(),
            "Example",
            IntegrationStatus::Planned,
            "Test.",
        )
        .with_auth_methods([AuthMethod::OAuth2])
        .with_capabilities([Capability::AchievementSchema])
        .with_metric(other, "Gamerscore")
        .with_documentation_url("http://insecure.example");
        assert_eq!(
            rules(&check_descriptor(&descriptor)),
            vec![
                "descriptor.metric_namespace",
                "descriptor.metric_needs_points",
                "descriptor.https_urls",
            ]
        );
    }

    #[test]
    fn detects_inconsistent_unlocks() {
        let descriptor = retro_like();
        let mut snapshot = snapshot(&descriptor);
        snapshot
            .unlocks
            .push(unlock("missing", UnlockVariant::Standard, now()));
        snapshot.unlocks.push(unlock(
            "b",
            UnlockVariant::Standard,
            now() + TimeDelta::hours(1),
        ));
        snapshot
            .unlocks
            .push(unlock("a", UnlockVariant::Standard, now()));

        assert_eq!(
            rules(&check_achievements_snapshot(&descriptor, &snapshot, now())),
            vec![
                "snapshot.unlock_of_unknown_achievement",
                "snapshot.unlock_in_future",
                "snapshot.duplicate_unlock",
            ]
        );
    }

    #[test]
    fn fields_follow_declared_capabilities() {
        let descriptor = retro_like();
        let mut snapshot = snapshot(&descriptor);
        // Supported but marked unsupported, unsupported but given a value, and NotSynced.
        snapshot.achievements[0].score = Field::Unsupported;
        snapshot.achievements[0].trophy_grade = Field::Available(ah_domain::TrophyGrade::Gold);
        snapshot.achievements[1].description = Field::NotSynced;

        assert_eq!(
            rules(&check_achievements_snapshot(&descriptor, &snapshot, now())),
            vec![
                "snapshot.supported_field_marked_unsupported",
                "snapshot.unsupported_field_has_state",
                "snapshot.not_synced_from_adapter",
            ]
        );
    }

    #[test]
    fn hardcore_unlocks_and_scores_need_declarations() {
        let id = ProviderId::new("example").unwrap();
        let descriptor = ProviderDescriptor::new(
            id.clone(),
            "Example",
            IntegrationStatus::InDevelopment,
            "Test.",
        )
        .with_auth_methods([AuthMethod::OpenId2])
        .with_capabilities([
            Capability::AchievementSchema,
            Capability::AchievementProgress,
            Capability::UnlockTimestamps,
            Capability::AchievementPoints,
        ])
        .with_metric(ScoreKind::new(id.clone(), "points").unwrap(), "Points");

        let mut snapshot = snapshot(&descriptor);
        snapshot.achievements[1].score =
            Field::Available(Score::new(ScoreKind::new(id, "other").unwrap(), 5));

        assert_eq!(
            rules(&check_achievements_snapshot(&descriptor, &snapshot, now())),
            vec![
                "snapshot.undeclared_metric",
                "snapshot.hardcore_needs_capability",
            ]
        );
    }
}

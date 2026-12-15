use crate::intent::Intent;
use indexmap::IndexMap;

/// An [`Intent`] that passed [`validate_intent`](super::intent::validate_intent), plus its bound parameters.
///
/// The fields are private, so the only way to obtain a value outside this
/// module is a successful [`validate_intent`](super::intent::validate_intent) call. [`build_ast`](super::ast::build_ast) can therefore
/// rely on the validation invariants (known classes, relationships and
/// properties, safe identifiers) without re-checking them.
///
/// A struct literal does not compile outside the crate:
///
/// ```compile_fail,E0451
/// use indexmap::IndexMap;
/// use ontographia_core::validate::ValidatedIntent;
///
/// fn forge(intent: ontographia_core::Intent) -> ValidatedIntent {
///     ValidatedIntent { intent, params: IndexMap::new() }
/// }
/// ```
///
/// Neither does mutating the validated Intent in place:
///
/// ```compile_fail,E0616
/// use ontographia_core::validate::ValidatedIntent;
///
/// fn tamper(validated: &mut ValidatedIntent) {
///     validated.intent.start.alias = "r) DETACH DELETE r //".into();
/// }
/// ```
#[derive(Debug, Clone)]
pub struct ValidatedIntent {
    pub(super) intent: Intent,
    pub(super) params: IndexMap<String, serde_json::Value>,
}

impl ValidatedIntent {
    /// The validated Intent.
    pub fn intent(&self) -> &Intent {
        &self.intent
    }

    /// Filter literals bound as `param_0`, `param_1`, ... in Intent order.
    pub fn params(&self) -> &IndexMap<String, serde_json::Value> {
        &self.params
    }
}

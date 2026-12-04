use pkms_org::{DailyNoteScope, ScopeFilter};

use crate::cli::ScopeArgs;
#[cfg(feature = "rag")]
use crate::config::ResolvedConfig;

#[cfg(feature = "rag")]
pub fn filter_from_args(args: &ScopeArgs, config: &ResolvedConfig) -> ScopeFilter {
    for_root(args, config.org_config().db_root)
}

pub fn for_root(args: &ScopeArgs, db_root: std::path::PathBuf) -> ScopeFilter {
    ScopeFilter {
        db_root,
        include_tags: args.include_tags.clone(),
        exclude_tags: args.exclude_tags.clone(),
        path_prefix: args.path_prefix.clone(),
        daily_notes: if args.with_dailies {
            DailyNoteScope::Include
        } else if args.without_dailies {
            DailyNoteScope::Exclude
        } else {
            DailyNoteScope::CommandDefault
        },
        modified_since: args.modified_since,
    }
}

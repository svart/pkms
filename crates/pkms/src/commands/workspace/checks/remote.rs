use super::{Catalog, Destination, Issue, RemoteFailure};
use crate::environment::RuntimeInputs;
use pkms_db::link_check::{
    LinkCheckBackend, LinkCheckJob, LinkCheckKind, LinkSource, SshFileCheckOptions,
    is_ssh_file_target, run_ssh_link_checks,
};
use pkms_org::parser::Link;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) fn check<'a>(
    catalog: &'a Catalog<'a>,
    home: &str,
    runtime: &RuntimeInputs,
    in_scope: &impl Fn(&Destination<'_>) -> bool,
) -> Vec<Issue<'a>> {
    let mut locations = BTreeMap::new();
    for doc in catalog
        .documents
        .iter()
        .filter(|doc| doc.source.name == home && super::links::is_org(doc))
    {
        for (line, link) in pkms_org::parser::parse_located_links(&doc.text) {
            if let Link::File(path) = link
                && is_ssh_file_target(&path)
            {
                let location = doc.destination(line, None);
                if in_scope(&location) {
                    locations
                        .entry((doc.path.clone(), path.to_string()))
                        .or_insert(location);
                }
            }
        }
    }
    let jobs = locations
        .iter()
        .map(|((path, target), location)| {
            LinkCheckJob::new(
                LinkCheckKind::File,
                LinkCheckBackend::Ssh,
                LinkSource::new(
                    location.uuid.unwrap_or_default(),
                    location.title,
                    path.clone(),
                ),
                target.clone(),
            )
        })
        .collect();
    let results = run_ssh_link_checks(jobs, &ssh_file_check_options(runtime));
    let issue = |path, target: String, message, error_kind| Issue {
        location: locations[&(path, target.clone())].clone(),
        kind: "remote_file_link",
        target,
        message,
        suggestion: None,
        remote: Some(RemoteFailure {
            backend: "ssh",
            error_kind,
        }),
    };
    results
        .broken
        .into_iter()
        .map(|item| {
            issue(
                item.source.path,
                item.target.path,
                "remote file or section not found".to_owned(),
                "not_found",
            )
        })
        .chain(results.errors.into_iter().map(|item| {
            issue(
                item.source.path,
                item.target.path,
                item.message,
                item.error_kind.as_str(),
            )
        }))
        .collect()
}

fn ssh_file_check_options(runtime: &RuntimeInputs) -> SshFileCheckOptions {
    let mut options = SshFileCheckOptions {
        default_user: default_ssh_user(runtime),
        agent_socket: runtime.var_os("SSH_AUTH_SOCK").map(PathBuf::from),
        ..SshFileCheckOptions::default()
    };
    if let Some(home) = &runtime.home_dir {
        options.known_hosts = home.join(".ssh").join("known_hosts");
        options.identity_files = default_identity_files(home);
    }
    options
}

fn default_ssh_user(runtime: &RuntimeInputs) -> String {
    runtime
        .non_empty_var("USER")
        .or_else(|| runtime.non_empty_var("LOGNAME"))
        .unwrap_or_default()
        .to_string()
}

fn default_identity_files(home: &Path) -> Vec<PathBuf> {
    ["id_ed25519", "id_ecdsa", "id_rsa"]
        .into_iter()
        .map(|name| home.join(".ssh").join(name))
        .filter(|path| path.is_file())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_ssh_options_from_injected_runtime_inputs() {
        let mut runtime = RuntimeInputs::from_values(&[
            ("USER", "alice"),
            ("SSH_AUTH_SOCK", "/run/user/1000/agent.sock"),
        ]);
        runtime.home_dir = Some(PathBuf::from("/home/alice"));

        let options = ssh_file_check_options(&runtime);

        assert_eq!(options.default_user, "alice");
        assert_eq!(
            options.agent_socket,
            Some(PathBuf::from("/run/user/1000/agent.sock"))
        );
        assert_eq!(
            options.known_hosts,
            PathBuf::from("/home/alice/.ssh/known_hosts")
        );
    }
}

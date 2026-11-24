use super::{LinkCheckBackend, LinkCheckJob, LinkCheckKind};
use crate::link_check::model::{
    LinkCheckErrorKind, LinkCheckOutcome, LinkCheckResults, link_check_broken, link_check_error,
};
use pkms_org::attachments::attachment_target_exists;
use pkms_org::link_check::LocalFileLinkChecker;
use rayon::prelude::*;
use std::path::Path;

pub fn check_local_link_job(job: LinkCheckJob, db_root: &Path) -> LinkCheckOutcome {
    check_local_link_job_with_home(job, db_root, None)
}

pub fn check_local_link_job_with_home(
    job: LinkCheckJob,
    db_root: &Path,
    home_dir: Option<&Path>,
) -> LinkCheckOutcome {
    check_local_link_job_with_checker(job, db_root, home_dir, &LocalFileLinkChecker::default())
}

fn check_local_link_job_with_checker(
    job: LinkCheckJob,
    db_root: &Path,
    home_dir: Option<&Path>,
    file_checker: &LocalFileLinkChecker,
) -> LinkCheckOutcome {
    let exists = match job.backend {
        LinkCheckBackend::Local => match job.target.kind {
            LinkCheckKind::File => {
                file_checker.target_exists(job.target.as_str(), &job.source.path, db_root, home_dir)
            }
            LinkCheckKind::Attachment => {
                attachment_target_exists(db_root, &job.source.uuid, job.target.as_str())
            }
        },
        LinkCheckBackend::Ssh => {
            return LinkCheckOutcome::Error(link_check_error(
                job,
                LinkCheckErrorKind::UnsupportedBackend,
                "SSH link jobs cannot be checked by the local checker",
            ));
        }
    };

    if exists {
        LinkCheckOutcome::Ok
    } else {
        LinkCheckOutcome::Broken(link_check_broken(job))
    }
}

pub fn run_local_link_checks(jobs: Vec<LinkCheckJob>, db_root: &Path) -> LinkCheckResults {
    run_local_link_checks_with_home(jobs, db_root, None)
}

pub fn run_local_link_checks_with_home(
    jobs: Vec<LinkCheckJob>,
    db_root: &Path,
    home_dir: Option<&Path>,
) -> LinkCheckResults {
    let file_checker = LocalFileLinkChecker::default();
    let outcomes: Vec<LinkCheckOutcome> = jobs
        .into_par_iter()
        .map(|job| check_local_link_job_with_checker(job, db_root, home_dir, &file_checker))
        .collect();
    let mut results = LinkCheckResults::default();
    for outcome in outcomes {
        match outcome {
            LinkCheckOutcome::Ok => {}
            LinkCheckOutcome::Broken(target) => results.broken.push(target),
            LinkCheckOutcome::Error(target) => results.errors.push(target),
        }
    }
    results.sort();
    results
}

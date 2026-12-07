//! Background job helpers: run an engine operation on a worker thread and
//! expose its progress to the UI.

use std::sync::Arc;
use std::thread;

use crate::engine::{ArchiveInfo, CreatePlan, ExtractPlan, InputFile, Job, Progress, Stats};
use crate::SzError;
use crate::tr;

/// Spawn `f` with a fresh [`Job`] and return the shared progress object.
pub fn spawn<F>(title: &str, f: F) -> Arc<Progress>
where
    F: FnOnce(Job) -> std::result::Result<Stats, SzError> + Send + 'static,
{
    let progress = Arc::new(Progress::default());
    {
        let mut t = progress.title.lock().unwrap_or_else(|e| e.into_inner());
        *t = title.to_string();
    }
    let job = Job::new(progress.clone());
    let shared = progress.clone();
    thread::spawn(move || {
        let outcome = f(job);
        match outcome {
            Ok(stats) => shared.finish(Ok(stats)),
            Err(SzError::Cancelled) => shared.finish(Err("Cancelled".to_string())),
            Err(e) => shared.finish(Err(e.to_string())),
        }
    });
    progress
}

/// Extract in the background.
pub fn spawn_extract(info: Arc<ArchiveInfo>, plan: ExtractPlan) -> Arc<Progress> {
    let title = if plan.all {
        tr!("Extracting")
    } else {
        tr!("Extracting selected files")
    };
    spawn(title, move |job| crate::engine::extract(&info, &plan, &job))
}

/// Test in the background.
pub fn spawn_test(info: Arc<ArchiveInfo>) -> Arc<Progress> {
    spawn(tr!("Testing archive"), move |job| crate::engine::test(&info, &job))
}

/// Create one archive per input ("Compress to each file name").
pub fn spawn_create_each(plans: Vec<(CreatePlan, Vec<InputFile>)>) -> Arc<Progress> {
    spawn(tr!("Archiving"), move |job| {
        let mut total = Stats::default();
        for (plan, inputs) in plans {
            job.check()?;
            let s = crate::engine::create(&plan, &inputs, &job)?;
            total.files += s.files;
            total.bytes += s.bytes;
        }
        Ok(total)
    })
}

/// Create a single archive in the background.
pub fn spawn_create(plan: CreatePlan, inputs: Vec<InputFile>) -> Arc<Progress> {
    let target = plan.target.clone();
    spawn(tr!("Archiving"), move |job| {
        let stats = crate::engine::create(&plan, &inputs, &job)?;
        if plan.test_after {
            let ctx = crate::engine::ReadCtx::default();
            if let Ok(fresh) = crate::engine::open(&target, &ctx) {
                let _ = crate::engine::test(&fresh, &job)?;
            }
        }
        Ok(stats)
    })
}

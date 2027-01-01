use std::{future::ready, io};

use tokio::{
    runtime, select,
    signal::unix::{SignalKind, signal},
    task::yield_now,
};

/// Runs the work until it ends. Returns `None` if someone presses Ctrl+C before that.
pub(super) fn run_until_ctrl_c<T>(work: impl Future<Output = T>) -> io::Result<Option<T>> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    let result = runtime.block_on(async {
        // keeps Ctrl+C from ending `install` after the work too because tokio never removes the
        // handler
        let mut interrupt = signal(SignalKind::interrupt())?;
        let result = select! {
            _ = interrupt.recv() => return Ok(None),
            result = work => result,
        };

        // checks for Ctrl+C again because the work can fail before tokio reports the signal (Ctrl+C
        // also ends the programs that the work waits for)
        yield_now().await;
        select! {
            biased;
            _ = interrupt.recv() => Ok(None),
            () = ready(()) => Ok(Some(result)),
        }
    });

    // ends without the last DNS lookup because it can take several seconds after Ctrl+C
    runtime.shutdown_background();
    result
}

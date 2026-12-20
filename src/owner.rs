//! Device owner approval. A context belongs to a single request.

pub(crate) async fn authenticate(reason: String) -> Result<(), &'static str> {
    #[cfg(target_os = "macos")]
    {
        tokio::task::spawn_blocking(move || native(&reason))
            .await
            .map_err(|_| "device owner authentication unavailable")?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = reason;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn native(reason: &str) -> Result<(), &'static str> {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::NSError;
    use objc2_foundation::NSString;
    use objc2_local_authentication::LAContext;
    use objc2_local_authentication::LAPolicy;

    let policy = LAPolicy::DeviceOwnerAuthentication;
    let (tx, rx) = std::sync::mpsc::channel();
    let reply = RcBlock::new(move |approved: Bool, _: *mut NSError| {
        let _ = tx.send(approved.as_bool());
    });
    // SAFETY: the context stays on this worker. The system copies the
    // block, whose only capture is an owned, thread-safe sender. Never
    // dereference the callback's borrowed error or call LA from it.
    unsafe {
        let context = LAContext::new();
        context
            .canEvaluatePolicy_error(policy)
            .map_err(|_| "device owner authentication unavailable")?;
        context.evaluatePolicy_localizedReason_reply(policy, &NSString::from_str(reason), &reply);
        let result = rx.recv_timeout(std::time::Duration::from_secs(40));
        context.invalidate();
        match result {
            Ok(true) => Ok(()),
            Ok(false) => Err("device owner authentication cancelled or refused"),
            Err(_) => Err("device owner authentication unavailable or timed out"),
        }
    }
}

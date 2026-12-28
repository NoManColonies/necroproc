//! Process-local exclusions for libtest. Acquire before creating fixtures.

use tokio::sync::Semaphore;
use tokio::sync::SemaphorePermit;

use crate::config::ServerLayer;
use crate::config::current_server_layer;
use crate::config::install_server_layer;

pub(crate) static TCP: Semaphore = Semaphore::const_new(1);
static SERVER: Semaphore = Semaphore::const_new(1);

/// Only for synchronous tests, outside a Tokio runtime.
pub(crate) fn wait<T>(acquire: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(acquire)
}

pub(crate) struct ServerGuard {
    previous: Option<ServerLayer>,
    _permit: SemaphorePermit<'static>,
}

impl Drop for ServerGuard {
    fn drop(&mut self) {
        install_server_layer(self.previous.take());
    }
}

pub(crate) async fn server() -> ServerGuard {
    let permit = SERVER.acquire().await.unwrap();
    ServerGuard {
        previous: current_server_layer(),
        _permit: permit,
    }
}

pub(crate) fn server_sync() -> ServerGuard {
    wait(server())
}

#[tokio::test]
async fn tcp_waits_for_its_owner_but_the_server_layer_is_independent() {
    let first = TCP.acquire().await.unwrap();
    let mut next = std::pin::pin!(TCP.acquire());
    std::future::poll_fn(|cx| {
        assert!(next.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    })
    .await;
    let _server = server().await;
    assert!(SERVER.try_acquire().is_err());
    drop(first);
    let _second = next.await.unwrap();
}

#[test]
fn a_panicking_owner_restores_the_layer_before_the_next_reader() {
    let guard = server_sync();
    let previous = guard.previous.as_ref().map(|layer| layer.root_dir.clone());
    let result = std::panic::catch_unwind(move || {
        let _owner = guard;
        install_server_layer(Some(ServerLayer {
            root_dir: "/unwind-fixture".into(),
            env_files: vec![],
            env: Default::default(),
        }));
        panic!("unwind the fixture");
    });
    assert!(result.is_err());
    let _reader = server_sync();
    assert_eq!(current_server_layer().map(|layer| layer.root_dir), previous);
}

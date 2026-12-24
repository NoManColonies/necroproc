use super::*;
use crate::wire::SealConfigResponse;
use crate::wire::UnsealConfigResponse;

pub async fn run(config: Option<&Path>, seal: bool) -> Result<(), Error> {
    let verb = if seal { "config seal" } else { "config unseal" };
    if !cfg!(target_os = "macos") {
        return Err(VerdictSnafu {
            message: format!("{verb} needs macOS device owner authentication"),
        }
        .build());
    }
    send(probe(config).await?, config, seal, verb).await
}

async fn send(
    client: Option<Client>,
    config: Option<&Path>,
    seal: bool,
    verb: &str,
) -> Result<(), Error> {
    let Some(client) = client else {
        return no_daemon(if seal {
            "there is nothing to seal"
        } else {
            "there is nothing to unseal"
        });
    };
    warn_version_mismatch(&client, config, verb);
    let digest = if seal {
        let reply: SealConfigResponse = client
            .post_json("/config/seal", &())
            .await
            .map_err(refusal)?;
        Some(reply.digest)
    } else {
        client
            .post_json::<_, UnsealConfigResponse>("/config/unseal", &())
            .await
            .map_err(refusal)?;
        None
    };
    emit(&mut stdout(), receipt(digest).as_bytes())
}

fn receipt(digest: Option<String>) -> String {
    match digest {
        Some(digest) => format!("config sealed (digest {digest})\n"),
        None => "config unsealed\n".into(),
    }
}

#[test]
fn seal_receipts() {
    assert_eq!(receipt(Some("abc".into())), "config sealed (digest abc)\n");
    assert_eq!(receipt(None), "config unsealed\n");
}

#[tokio::test]
async fn seal_verbs_succeed_without_a_daemon() {
    send(None, None, true, "config seal").await.unwrap();
    send(None, None, false, "config unseal").await.unwrap();
}

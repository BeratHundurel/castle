use std::sync::Arc;

use anyhow::{Result, bail};
use rmcp::{
    RoleServer, ServiceExt,
    service::{RxJsonRpcMessage, TxJsonRpcMessage},
    transport::{Transport, async_rw::AsyncRwTransport, stdio},
};
use tokio::sync::Notify;

use crate::server::CastleServer;

pub(crate) async fn serve(server: CastleServer) -> Result<()> {
    let output_closed = Arc::new(Notify::new());
    let (input, output) = stdio();
    let transport = DisconnectTransport {
        inner: AsyncRwTransport::new_server(input, output),
        output_closed: output_closed.clone(),
    };
    let service = tokio::select! {
        result = server.serve(transport) => result?,
        _ = output_closed.notified() => bail!("MCP client closed the response pipe"),
    };
    let cancellation = service.cancellation_token();
    let waiting = service.waiting();
    tokio::pin!(waiting);
    tokio::select! {
        result = &mut waiting => {
            result?;
            Ok(())
        },
        _ = output_closed.notified() => {
            cancellation.cancel();
            waiting.await?;
            bail!("MCP client closed the response pipe");
        },
    }
}

struct DisconnectTransport<T> {
    inner: T,
    output_closed: Arc<Notify>,
}

impl<T: Transport<RoleServer>> Transport<RoleServer> for DisconnectTransport<T> {
    type Error = T::Error;

    fn send(
        &mut self,
        message: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let send = self.inner.send(message);
        let output_closed = self.output_closed.clone();
        async move {
            let result = send.await;
            if result.is_err() {
                output_closed.notify_one();
            }
            result
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        self.inner.receive().await
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.inner.close().await
    }
}

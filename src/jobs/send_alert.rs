use laravel::queue::{Queueable, job};
use laravel::str::Uuid;

use crate::actions::alerts::{self, Alert};
use crate::models::NotificationChannel;

#[derive(Queueable)]
pub struct SendAlert {
    pub channel_id: Uuid,
    pub alert: Alert,
}

#[job(tries = 3, backoff = [10.seconds(), 1.minutes()], timeout = 30.seconds())]
impl SendAlert {
    async fn handle(self) -> laravel::Result<()> {
        let Some(channel) = NotificationChannel::find(self.channel_id).await? else {
            return Ok(());
        };

        if !channel.enabled {
            return Ok(());
        }

        alerts::deliver(&channel, &self.alert).await?;

        // The alert is out, so failing the job over its record would only send it a second time.
        if let Err(error) = alerts::record(&channel, &self.alert, None).await {
            laravel::report(error);
        }

        Ok(())
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        let Some(channel) = NotificationChannel::find(self.channel_id).await? else {
            return Ok(());
        };

        alerts::record(&channel, &self.alert, Some(error)).await
    }
}

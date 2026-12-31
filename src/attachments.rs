use crate::client::HyperConnector;
use crate::error::Result;
use serde::{Deserialize, Serialize};
use slack_morphism::prelude::*;

/// A legacy attachment, where Alert Manager and other bots put their content.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pretext: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<SlackMessageAttachmentFieldObject>>,
}

impl Attachment {
    /// The title and text, or the fallback if there is neither.
    fn lines(&self) -> Vec<&str> {
        let lines = Self::non_empty([&self.title, &self.text]);
        if lines.is_empty() {
            Self::non_empty([&self.fallback])
        } else {
            lines
        }
    }

    fn non_empty<const N: usize>(parts: [&Option<String>; N]) -> Vec<&str> {
        parts
            .into_iter()
            .filter_map(|p| p.as_deref())
            .filter(|p| !p.is_empty())
            .collect()
    }

    /// What people read of a message: its text, then its attachments.
    pub fn message_body(text: &str, attachments: &[Self]) -> String {
        std::iter::once(text)
            .filter(|t| !t.is_empty())
            .chain(attachments.iter().flat_map(Self::lines))
            .collect::<Vec<_>>()
            .join("\n  ")
    }
}

/// slack-morphism does not read `title_link` and `pretext`.
impl From<SlackMessageAttachment> for Attachment {
    fn from(a: SlackMessageAttachment) -> Self {
        Self {
            title: a.title,
            title_link: None,
            pretext: None,
            text: a.text,
            fallback: a.fallback,
            color: a.color,
            fields: a.fields,
        }
    }
}

/// A slack-morphism message, with its attachments read in full.
#[derive(Debug, Deserialize)]
pub struct WithAttachments<M> {
    pub attachments: Option<Vec<Attachment>>,
    #[serde(flatten)]
    pub message: M,
}

pub type HistoryMessage = WithAttachments<SlackHistoryMessage>;

impl HistoryMessage {
    /// Same as `conversations_history` of slack-morphism.
    pub async fn history(
        session: &SlackClientSession<'_, HyperConnector>,
        req: &SlackApiConversationsHistoryRequest,
    ) -> Result<Vec<Self>> {
        let params = vec![
            ("channel", req.channel.as_ref().map(|c| c.0.clone())),
            ("limit", req.limit.map(|l| l.to_string())),
            ("inclusive", req.inclusive.map(|i| i.to_string())),
            ("latest", req.latest.as_ref().map(|t| t.0.clone())),
            ("oldest", req.oldest.as_ref().map(|t| t.0.clone())),
        ];
        let response: MessagesResponse = session
            .http_session_api
            .http_get(
                "conversations.history",
                &params,
                Some(&SLACK_TIER3_METHOD_CONFIG),
            )
            .await?;
        Ok(response.messages)
    }

    /// Same as `conversations_replies` of slack-morphism.
    pub async fn replies(
        session: &SlackClientSession<'_, HyperConnector>,
        req: &SlackApiConversationsRepliesRequest,
    ) -> Result<Vec<Self>> {
        let params = vec![
            ("channel", Some(req.channel.0.clone())),
            ("ts", Some(req.ts.0.clone())),
            ("limit", req.limit.map(|l| l.to_string())),
        ];
        let response: MessagesResponse = session
            .http_session_api
            .http_get(
                "conversations.replies",
                &params,
                Some(&SLACK_TIER3_METHOD_CONFIG),
            )
            .await?;
        Ok(response.messages)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct MessagesResponse {
    pub(crate) messages: Vec<HistoryMessage>,
}

#[derive(Debug, Deserialize)]
pub struct Pin {
    pub created: SlackDateTime,
    pub created_by: SlackUserId,
    pub message: Option<WithAttachments<SlackMessage>>,
}

impl Pin {
    /// Same as `pins_list` of slack-morphism.
    pub async fn list(
        session: &SlackClientSession<'_, HyperConnector>,
        channel: &SlackChannelId,
    ) -> Result<Vec<Self>> {
        let response: PinsResponse = session
            .http_session_api
            .http_get(
                "pins.list",
                &vec![("channel", Some(channel.0.clone()))],
                Some(&SLACK_TIER2_METHOD_CONFIG),
            )
            .await?;
        Ok(response.items)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct PinsResponse {
    pub(crate) items: Vec<Pin>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// An alert as Alert Manager posts it, with an empty `text`.
    fn alert() -> serde_json::Value {
        json!({
            "type": "message",
            "subtype": "bot_message",
            "ts": "1786101111.549469",
            "text": "",
            "bot_id": "B000000001",
            "attachments": [{
                "id": 1,
                "color": "a30200",
                "fallback": "[FIRING:1] Disk almost full | <https://alerts.example.com>",
                "title": "Disk almost full",
                "title_link": "https://alerts.example.com/disk",
                "text": "Disk of node-1 is 95% full.",
                "fields": [{"title": "Severity", "value": "critical", "short": true}],
                "mrkdwn_in": ["text"],
                "actions": [{"id": "1", "type": "button", "text": "Query", "url": "https://alerts.example.com"}]
            }]
        })
    }

    fn alert_attachment() -> serde_json::Value {
        json!({
            "title": "Disk almost full",
            "title_link": "https://alerts.example.com/disk",
            "text": "Disk of node-1 is 95% full.",
            "fallback": "[FIRING:1] Disk almost full | <https://alerts.example.com>",
            "color": "a30200",
            "fields": [{"title": "Severity", "value": "critical", "short": true}]
        })
    }

    #[test]
    fn messages_keep_attachments() {
        let response: MessagesResponse = serde_json::from_value(json!({
            "ok": true,
            "messages": [alert(), {"type": "message", "ts": "1786101112.000100", "text": "plain"}]
        }))
        .unwrap();

        let [alert, plain] = &response.messages[..] else {
            panic!("expected two messages");
        };
        assert_eq!(alert.message.origin.ts.0, "1786101111.549469");
        assert_eq!(
            serde_json::to_value(&alert.attachments).unwrap(),
            json!([alert_attachment()])
        );
        assert_eq!(plain.attachments, None);
        assert_eq!(plain.message.content.text.as_deref(), Some("plain"));
    }

    #[test]
    fn pins_keep_attachments() {
        let response: PinsResponse = serde_json::from_value(json!({
            "ok": true,
            "items": [{
                "type": "message",
                "channel": "C000000001",
                "created": 1786101111,
                "created_by": "U000000001",
                "message": alert()
            }]
        }))
        .unwrap();

        let message = response.items[0].message.as_ref().unwrap();
        assert_eq!(
            serde_json::to_value(&message.attachments).unwrap(),
            json!([alert_attachment()])
        );
    }

    #[test]
    fn body_prints_title_and_text() {
        let attachment: Attachment = serde_json::from_value(alert_attachment()).unwrap();
        assert_eq!(
            Attachment::message_body("", std::slice::from_ref(&attachment)),
            "Disk almost full\n  Disk of node-1 is 95% full."
        );
        assert_eq!(
            Attachment::message_body("hello", &[attachment]),
            "hello\n  Disk almost full\n  Disk of node-1 is 95% full."
        );
    }

    #[test]
    fn body_prints_fallback_without_title_and_text() {
        let attachment = Attachment {
            text: Some(String::new()),
            fallback: Some("the fallback".to_string()),
            ..Default::default()
        };
        assert_eq!(Attachment::message_body("", &[attachment]), "the fallback");
    }
}

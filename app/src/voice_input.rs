//! Only the final local recognition result can start a Pocket action.
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum Decision<'a> {
    Wait,
    Submit(&'a str),
    Retry,
}

pub fn final_command(reply: &Value, connection: i32, phone: bool) -> Decision<'_> {
    let text = reply["text"].as_str().unwrap_or_default().trim();
    if reply["phase"] != "done" || text.is_empty() {
        return Decision::Retry;
    }
    match connection {
        -1 if !phone => Decision::Wait,
        n if n < 0 && !phone => Decision::Retry,
        _ => Decision::Submit(text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn partial_failed_and_cancelled_results_never_submit() {
        for phase in [
            "listening",
            "preparing",
            "error",
            "cancelled",
            "busy",
            "unknown",
        ] {
            assert_eq!(
                final_command(&json!({"phase":phase,"text":"시계 열어"}), 1, false),
                Decision::Retry
            );
        }
        assert_eq!(
            final_command(&json!({"phase":"done","text":"  "}), 0, false),
            Decision::Retry
        );
    }

    #[test]
    fn only_final_speech_is_sent_after_target_resolution() {
        let result = json!({"phase":"done","text":"네이버 지도 열어 줘"});
        assert_eq!(final_command(&result, -1, false), Decision::Wait);
        assert_eq!(final_command(&result, -2, false), Decision::Retry);
        for (connection, phone) in [(0, false), (1, false), (-1, true)] {
            assert_eq!(
                final_command(&result, connection, phone),
                Decision::Submit("네이버 지도 열어 줘")
            );
        }
    }
}

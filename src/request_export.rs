use csv::{QuoteStyle, Terminator, WriterBuilder};
use serde::{ser::SerializeSeq, Serialize, Serializer};

use crate::models::{RequestCapture, RequestLog};

#[derive(Clone, Copy)]
pub enum ExportFormat {
    Json,
    Csv,
    Txt,
}

impl ExportFormat {
    pub fn dialog(self) -> rfd::AsyncFileDialog {
        let (extension, label) = match self {
            Self::Json => ("json", "JSON 文件"),
            Self::Csv => ("csv", "CSV 文件"),
            Self::Txt => ("txt", "文本文件"),
        };
        rfd::AsyncFileDialog::new()
            .set_title("导出请求记录")
            .set_file_name(format!(
                "easyapi-requests-{}.{}",
                chrono::Local::now().format("%Y%m%d-%H%M%S"),
                extension
            ))
            .add_filter(label, &[extension])
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Record<'a> {
    #[serde(flatten)]
    log: &'a RequestLog,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture: Option<RequestCapture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_read_error: Option<String>,
}

pub fn json(
    logs: &[RequestLog],
    include_content: bool,
    mut read_capture: impl FnMut(&str) -> Result<RequestCapture, String>,
) -> Result<(String, usize), String> {
    // Serialize each capture before reading the next one.
    let mut bytes = Vec::new();
    let mut serializer = serde_json::Serializer::pretty(&mut bytes);
    let mut sequence = (&mut serializer)
        .serialize_seq(Some(logs.len()))
        .map_err(|error| error.to_string())?;
    let mut failures = 0;
    for log in logs {
        let mut record = Record {
            log,
            capture: None,
            capture_read_error: None,
        };
        if include_content && log.content_captured {
            match read_capture(&log.id) {
                Ok(capture) => record.capture = Some(capture),
                Err(error) => {
                    record.capture_read_error = Some(error);
                    failures += 1;
                }
            }
        }
        sequence
            .serialize_element(&record)
            .map_err(|e| e.to_string())?;
    }
    sequence.end().map_err(|e| e.to_string())?;
    let content = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    Ok((content, failures))
}

pub fn csv(logs: &[RequestLog]) -> Result<String, String> {
    let mut bytes = concat!(
        "\u{feff}id,startedAt,providerId,providerName,model,statusCode,outcome,",
        "durationMs,requestBytes,retryCount,inputTokens,outputTokens,totalTokens,",
        "cachedInputTokens,reasoningTokens,contentCaptured,error\r\n"
    )
    .as_bytes()
    .to_vec();
    let mut writer = WriterBuilder::new()
        .quote_style(QuoteStyle::Always)
        .terminator(Terminator::CRLF)
        .from_writer(&mut bytes);
    for log in logs {
        writer
            .write_record([
                text(Some(&log.id)),
                text(Some(&log.started_at)),
                text(log.provider_id.as_deref()),
                text(log.provider_name.as_deref()),
                text(log.model.as_deref()),
                number(log.status_code),
                text(Some(&log.outcome)),
                log.duration_ms.to_string(),
                number(log.request_bytes),
                log.retry_count.to_string(),
                number(log.input_tokens),
                number(log.output_tokens),
                number(log.total_tokens),
                number(log.cached_input_tokens),
                number(log.reasoning_tokens),
                log.content_captured.to_string(),
                text(log.error.as_deref()),
            ])
            .map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())?;
    drop(writer);
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn text(value: Option<&str>) -> String {
    let value = value.unwrap_or_default();
    // Excel may evaluate formula-like strings even when the cells are quoted.
    if value
        .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .starts_with(['=', '+', '-', '@'])
    {
        return format!("'{value}");
    }
    value.to_owned()
}

fn number(value: Option<impl ToString>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn log(id: &str) -> RequestLog {
        RequestLog {
            id: id.into(),
            started_at: "2026-11-05T01:02:03Z".into(),
            provider_id: None,
            provider_name: Some("中文 Provider".into()),
            model: None,
            status_code: Some(200),
            outcome: "completed".into(),
            duration_ms: 100,
            request_bytes: Some(0),
            retry_count: 0,
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            cached_input_tokens: None,
            reasoning_tokens: None,
            content_captured: true,
            error: None,
        }
    }

    #[test]
    fn json_preserves_raw_captures_and_continues_after_a_read_error() {
        let records = [
            log("missing"),
            log("present"),
            RequestLog {
                content_captured: false,
                ..log("uncaptured")
            },
        ];
        let response = "data: {\"delta\":\"你好\"}\n\ndata: [DONE]\n\n";
        let mut reads = Vec::new();
        let (content, failures) = super::json(&records, true, |id| {
            reads.push(id.to_owned());
            if id == "missing" {
                return Err("文件不可读".into());
            }
            Ok(RequestCapture {
                request_content_type: None,
                response_content_type: Some("text/event-stream".into()),
                request_content: Some(String::new()),
                response_content: Some(response.into()),
                request_captured_bytes: 0,
                response_captured_bytes: response.len() as i64,
                request_complete: true,
                response_complete: false,
                capture_error: None,
            })
        })
        .unwrap();

        assert_eq!(reads, ["missing", "present"]);
        assert_eq!(failures, 1);
        let value: Value = serde_json::from_str(&content).unwrap();
        assert_eq!(value[0]["captureReadError"], json!("文件不可读"));
        assert_eq!(value[1]["capture"]["requestContent"], json!(""));
        assert_eq!(value[1]["capture"]["responseContent"], json!(response));
        assert_eq!(value[1]["capture"]["responseComplete"], json!(false));
        assert_eq!(value[2], serde_json::to_value(&records[2]).unwrap());
    }

    #[test]
    fn metadata_json_never_opens_capture_files() {
        let records = [log("metadata")];
        let (content, failures) =
            super::json(&records, false, |_| panic!("unexpected capture read")).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&content).unwrap(),
            json!(records)
        );
        assert_eq!(failures, 0);
        assert_eq!(super::json(&[], true, |_| unreachable!()).unwrap().0, "[]");
    }

    #[test]
    fn csv_preserves_excel_encoding_quoting_and_numeric_values() {
        let record = RequestLog {
            provider_name: Some("中文,\"测试\"\n下一行".into()),
            duration_ms: -1,
            input_tokens: Some(0),
            output_tokens: Some(42),
            content_captured: false,
            ..log("request-1")
        };
        let content = super::csv(&[record]).unwrap();
        assert!(content.starts_with("\u{feff}id,startedAt,"));
        assert!(content
            .contains("inputTokens,outputTokens,totalTokens,cachedInputTokens,reasoningTokens"));
        assert!(content.contains("\"中文,\"\"测试\"\"\n下一行\""));
        assert!(
            content.contains("\"-1\",\"0\",\"0\",\"0\",\"42\",\"\",\"\",\"\",\"false\",\"\"\r\n")
        );
        assert_eq!(super::csv(&[]).unwrap().lines().count(), 1);
    }

    #[test]
    fn csv_neutralizes_formula_like_text() {
        for value in [
            "=HYPERLINK(1)",
            "+cmd",
            "-cmd",
            "@SUM(1)",
            " \t=1+1",
            "\r=1",
            "\n@cmd",
            "\u{feff}=1",
        ] {
            let record = RequestLog {
                error: Some(value.into()),
                ..log("request-1")
            };
            assert!(super::csv(&[record])
                .unwrap()
                .contains(&format!("\"'{value}\"")));
        }
    }
}

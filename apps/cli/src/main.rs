mod client;

fn main() {}

#[cfg(test)]
mod tests {
    use crate::client::{Client, types::StartRun};
    use httpmock::prelude::*;

    #[tokio::test]
    async fn start_posts_prompt_to_v1_runs() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v1/runs")
                .json_body(serde_json::json!({ "prompt": "hi" }));
            then.status(201)
                .header("content-type", "application/json")
                .json_body(serde_json::json!({
                    "id": "r1", "prompt": "hi", "state": "running",
                    "createdAt": "2026-01-01T00:00:00Z"
                }));
        });

        let client = Client::new(&server.base_url()).expect("build client");
        let run = client
            .runs_start()
            .body(StartRun {
                prompt: "hi".into(),
            })
            .send()
            .await
            .expect("start run");

        mock.assert();
        assert_eq!(run.id, "r1");
    }
}

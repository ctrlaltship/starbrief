# Notifications

Start with a digest from any platform. Each language keeps its own rankings.

```sh
starbrief --language Rust --rank both --limit 3 --format json > digest.json
```

## Direct delivery

| Destination | Command | Credentials supplied by the runner |
| --- | --- | --- |
| Slack | `starbrief notify slack --input digest.json --channel C0123456789` | `SLACK_TOKEN` with `chat:write`. Invite the bot to the channel. |
| Teams | `starbrief notify teams --input digest.json` | `TEAMS_WEBHOOK_URL` from the Teams Workflows webhook trigger. For a restricted trigger, set `TEAMS_BEARER_TOKEN` to an Entra access token accepted by that workflow. |

An empty digest skips delivery. Slack success means Slack confirmed the post. Teams success means the workflow accepted the request. Starbrief reports errors on stderr and exits nonzero. If a connection drops after submission, check the channel or workflow run before retrying.

## Company CI with managed identity

1. In the daily scan job, render the message and publish the resulting JSON as a pipeline artifact. This job needs no messaging credentials.
2. In a trusted posting job, use the CI service connection or managed identity to read your Slack bot token from the secret store. Supply it to your existing Slack sender as `SLACK_TOKEN`. Keep the destination channel in trusted CI configuration.

```sh
starbrief notify slack --input digest.json --render-only > slack.json
```

For a sender that reads a root message and thread replies, create its input in the posting job. Skip the sender when `messages.json` is empty.

```sh
jq --arg channel "$SLACK_CHANNEL_ID" '
  if . == null then empty
  elif (.text | type) == "string" and (.blocks | type) == "array" then
    {message: {channel: $channel, text, blocks, mrkdwn: false,
               unfurl_links: false, unfurl_media: false}, replies: []}
  else error("invalid Slack message") end
' slack.json > messages.json
```

`notify teams --render-only` produces an Adaptive Card in a Teams Workflows envelope. Both renderers accept stdin, produce JSON `null` for an empty digest, and default to today in UTC. Pass `--date YYYY-MM-DD` to preserve the reporting date when replaying a digest. The input limit is 2 MiB. If a provider payload exceeds its size limit, reduce `--limit` or send each language separately.

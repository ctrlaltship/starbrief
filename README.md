<p align="center">
  <img src="docs/assets/logo.svg" alt="starbrief" width="216">
</p>

<p align="center">GitHub Trending in your terminal, Slack, or Teams.</p>

## Install

```sh
brew install ctrlaltship/tap/starbrief
```

[Download for macOS, Linux, or Windows](https://github.com/ctrlaltship/starbrief/releases/latest) · x64 and ARM64

## Run

```sh
starbrief
starbrief --language rust --rank both
starbrief --language all --language go --limit 3 --format json
```

`trending` follows GitHub’s ranking. `stars-today` sorts the same page by stars gained today. `both` shows each ranking.

Defaults to the global top five. Scanning is token-free.

## Notify

```sh
starbrief --rank both --limit 3 --format json > digest.json
starbrief notify slack --input digest.json --render-only
```

[Send to Slack or Teams · Use CI-managed credentials](docs/notifications.md)

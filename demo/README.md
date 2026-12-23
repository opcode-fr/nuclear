# π set to music: the demonstrator

Invited browsers compute distant digits of π together, in a cascade and directly linked, while the page plays the known decimals. How it works and its limits: [design § 4.8](../docs/design.md).

| Directory | Role |
|---|---|
| `module/`, `module.wasm` | the calculation (BBP formula, integers only), and its version instrumented by the forge |
| `web/` | the page: music, WebRTC network, progress |
| `sounds.py`, `web/sound-*.mp3` | real instruments (pianos, vibraphone, kalimba, drums, glass), taken from [VCSL](https://github.com/sgossner/VCSL), CC0 |
| `directory/` | introductions and keeping of the logbook: Lambda, and a local version for trials |
| `aws/`, `deploy.py` | CloudFormation stacks `nuclear-pi*`; account and region come from the environment (see `deploy.py`) |

```sh
python3 demo/deploy.py deploy 10^10        # build, deploy, publish
python3 demo/deploy.py invite Paul 30      # a link for Paul, valid for 30 days
python3 demo/e2e.py chromium firefox       # full local trial (Playwright)
python3 demo/deploy.py delete              # remove everything but the key of the source
```

A guest can pass on their link with the "Share the invitation" button of the page. The invitation link contains a secret: send it privately, never in a ticket or a commit.

# Bench of the relay over the Internet (design § 6.4)

A relay on a small disposable ARM instance in an AWS sandbox account (`nuclear-relay`, tag `owner=nuclear`: parameters `Name` and `Owner` of the template), Caddy in front for `wss://`, driven through SSM only (no SSH). The instance shuts down and destroys itself after 4 h.

1. Deploy: `aws cloudformation deploy --stack-name nuclear-relay --template-file template.yaml --capabilities CAPABILITY_NAMED_IAM --tags owner=nuclear` (sandbox credentials, `eu-west-3`).
2. Static binary: `CC_aarch64_unknown_linux_musl=gcc cargo build --locked --release -p nuclear-node --features relay --target aarch64-unknown-linux-musl`, stripped, put in the stack's bucket, read by the instance through a presigned URL.
3. Through SSM: the binary in `/usr/local/bin/nuclear`, `nuclear-relay.service` (system user, key in `/var/lib/nuclear`), `Caddyfile` with `HOST` = `<ip-with-dashes>.sslip.io` (Let's Encrypt certificate obtained by Caddy).
4. Native gluons behind a NAT: `nuclear source … --relay ws://IP:7341 --no-direct`, then `nuclear gluon --follow <source> --relay ws://IP:7341`; each prints `nat=true`.
5. Browsers: `python3 bench/relay-aws/bench.py ws://IP:7341 wss://HOST` (same prerequisites as `ci/web.py e2e`).
6. Destroy: empty the bucket, then `aws cloudformation delete-stack --stack-name nuclear-relay`.

Result of December 21, 2026: `docs/design.md` § 6.4.

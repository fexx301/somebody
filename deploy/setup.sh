#!/bin/bash
# Turns a fresh Debian 13 machine into a ballot server: Parano1d's own node, our program, and HTTPS.
# Run as root from the repository's folder, with site/dist already built: deploy/setup.sh DOMAIN
# It can be run again, for a new version or another domain.
set -euo pipefail
domain=${1:?"which domain?"}
cd "$(dirname "$0")/.."
export DEBIAN_FRONTEND=noninteractive

apt-get update -q
apt-get install -qy caddy rsync rustup clang libclang-dev pkg-config curl sqlite3
id somebody &>/dev/null || useradd --system --home-dir /var/lib/somebody --create-home somebody
id builder &>/dev/null || useradd --system --home-dir /var/lib/builder --create-home builder
install -d -o somebody -g somebody -m 750 /var/lib/somebody /var/lib/somebody/node
install -d /etc/somebody /opt/parano1d /opt/somebody

# room for a busy moment
if [ ! -f /swapfile ]; then
  fallocate -l 2G /swapfile && chmod 600 /swapfile && mkswap /swapfile >/dev/null && swapon /swapfile
  echo '/swapfile none swap sw 0 0' >> /etc/fstab
fi

# Parano1d's official release, checked against the digest that GitHub publishes for it
if [ ! -x /opt/parano1d/parano1d ]; then
  file=parano1d-core-v2.1.0-linux-x86_64.tar.gz
  curl -fsSL -o "/tmp/$file" "https://github.com/ignotusnemo/parano1d/releases/download/v2.1.0/$file"
  echo "f7c0ca22899e6a157fd61d0e140ba67b8c69c5a60d5bad19c6d2269adc6973fa  /tmp/$file" | sha256sum --check --strict
  tar -xzf "/tmp/$file" -C /opt/parano1d && rm "/tmp/$file"
  [ -x /opt/parano1d/parano1d ] || install -m 755 "$(find /opt/parano1d -type f -name parano1d | head -1)" /opt/parano1d/parano1d
fi
cat > /etc/somebody/node.toml <<'T'
[network]
listen = "127.0.0.1:9600"
seeds = []
public_addresses = []
[storage]
backend = "mdbx"
path = "/var/lib/somebody/node"
[rpc]
listen = "127.0.0.1:9601"
[mining]
enabled = false
miner_address = ""
T

# our own program, built by a user that can do nothing else here
rsync -a --delete --exclude target --exclude node_modules ./ /var/lib/builder/src/
chown -R builder: /var/lib/builder
(cd /var/lib/builder/src && runuser -u builder -- env HOME=/var/lib/builder sh -c 'rustup default stable >/dev/null 2>&1; RUSTFLAGS="-C target-cpu=native" cargo build --release --locked -p somebody')
install -m 755 /var/lib/builder/src/target/release/somebody /usr/local/bin/somebody.new && mv /usr/local/bin/somebody.new /usr/local/bin/somebody
rm -rf /opt/somebody/site.new && cp -r site/dist /opt/somebody/site.new && rm -rf /opt/somebody/site && mv /opt/somebody/site.new /opt/somebody/site

install -m 644 deploy/*.service /etc/systemd/system/
install -m 644 deploy/Caddyfile /etc/caddy/Caddyfile
install -d /etc/systemd/system/caddy.service.d
printf '[Service]\nEnvironment=DOMAIN=%s\n' "$domain" > /etc/systemd/system/caddy.service.d/domain.conf
systemctl daemon-reload

# The published wallet. It may send finished cards home and nothing else, and it is in the README for everyone, so it
# is no secret. The wallet that the node made for itself is kept next to it.
home=/var/lib/somebody
if [ ! -f $home/published-wallet ]; then
  systemctl stop parano1d || true
  [ -f $home/node/wallet.key ] && cp -p $home/node/wallet.key $home/node/wallet.key.own
  printf %s 'somebody: sends cards home only.' | od -An -tx1 | tr -d ' \n' |
    runuser -u somebody -- /opt/parano1d/parano1d --config /etc/somebody/node.toml --data-dir $home/node --import-wallet-secret
  touch $home/published-wallet
fi
systemctl enable --now parano1d
systemctl is-active --quiet somebody-ballot && systemctl restart somebody-ballot || { systemctl enable somebody; systemctl restart somebody; }
systemctl enable somebody-try@1 somebody-try@2 somebody-try@3
systemctl restart somebody-try@1 somebody-try@2 somebody-try@3
systemctl restart caddy
echo "done: https://$domain"

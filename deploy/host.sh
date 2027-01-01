#!/bin/bash
# Prepares a ballot under https://DOMAIN/b/NAME/ballot/ without starting it. Run as root on the server:
#   deploy/host.sh NAME PORT < paper.json
# Then, whoever may send its cards home starts it: systemctl enable --now somebody-ballot@NAME
set -euo pipefail
name=${1:?"which name?"} port=${2:?"which port?"}
[[ $name =~ ^[a-z0-9-]+$ && $port =~ ^[0-9]+$ ]] || { echo "small letters and digits only"; exit 1; }
[ -e "/var/lib/somebody/$name" ] && { echo "$name exists already"; exit 1; }
install -d -o somebody -g somebody -m 750 "/var/lib/somebody/$name"
install -o somebody -g somebody -m 640 /dev/stdin "/var/lib/somebody/$name/paper.json"
runuser -u somebody -- /usr/local/bin/somebody paper "/var/lib/somebody/$name/paper.json"
echo "PORT=$port" > "/etc/somebody/$name.env"
install -d /etc/caddy/ballots
printf 'handle_path /b/%s/* {\n\treverse_proxy 127.0.0.1:%s\n}\n' "$name" "$port" > "/etc/caddy/ballots/$name"
systemctl reload caddy || systemctl restart caddy

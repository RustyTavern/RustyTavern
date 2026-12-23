# HTTPS

A phone or another computer should reach RustyTavern over HTTPS: passwords and chats then cross the network encrypted, and browsers only allow installing the PWA and some features (clipboard, camera) on HTTPS pages. There are two ways to get it:

- Give RustyTavern a certificate and it answers HTTPS itself.
- Put a proxy that already has a certificate in front: Tailscale Serve, Caddy or nginx.

Either way, every account needs a password first (`rustytavern user passwd <name>`), and the server refuses to start until they have one.

## Your own certificate

```
rustytavern --host 0.0.0.0 --tls-cert /path/fullchain.pem --tls-key /path/privkey.pem
```

| Flag | Environment variable | File |
| --- | --- | --- |
| `--tls-cert` | `RUSTYTAVERN_TLS_CERT` | PEM: the certificate, then any intermediates |
| `--tls-key` | `RUSTYTAVERN_TLS_KEY` | PEM: the private key, without a passphrase |

Both are needed together. The server then answers only HTTPS on its port (HTTP/2 and HTTP/1.1); there is no redirect from `http://`. The session cookie is marked `Secure`.

A file that is missing, unreadable, not PEM, or a key that does not belong to the certificate stops startup with a message naming the file. The files are read once at startup: restart RustyTavern after renewing a certificate.

Add `--headless` to run without the desktop window.

The desktop window cannot use your certificate, because it loads the server through `127.0.0.1` and no certificate of yours is valid for that address. It gets its own plain HTTP port instead: the one after the public port (8801 by default), or any free port when that one is taken. That port listens on `127.0.0.1` only, so other machines cannot reach it, and its session cookie is not marked `Secure`. "Open in browser" in the tray opens the same local address. Phones and other computers use the `https://` address.

In Docker, mount the files read-only and set the variables:

```
docker run -d --name rustytavern -p 8800:8800 -v rustytavern-data:/data \
  -v /etc/ssl/tavern:/certs:ro \
  -e RUSTYTAVERN_TLS_CERT=/certs/fullchain.pem -e RUSTYTAVERN_TLS_KEY=/certs/privkey.pem \
  rustytavern
```

The container runs as uid 65532, which must be able to read both files.

To try it with a self-signed certificate (browsers will warn; `curl` needs `--cacert`):

```
openssl req -x509 -newkey rsa:2048 -nodes -keyout key.pem -out cert.pem -days 30 \
  -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1"
rustytavern --headless --data-dir /tmp/rt-data --tls-cert cert.pem --tls-key key.pem
curl --cacert cert.pem https://localhost:8800/api/health
```

## Behind a proxy

Leave RustyTavern on `127.0.0.1` (the default) so only the proxy can reach it, and start it with `--trust-proxy` (or `RUSTYTAVERN_TRUST_PROXY=1`):

```
rustytavern --trust-proxy
```

`--trust-proxy` does two things:

- RustyTavern believes the proxy's `X-Forwarded-Proto` header, so the session cookie is marked `Secure` when the browser came in over HTTPS. Without the flag, forwarded headers are ignored: any client can send them.
- Every account must have a password, even though the server listens on localhost. The proxy makes it reachable from other machines, so the passwordless local account would be open to them.

Without the flag, RustyTavern still notices a proxy. A request that carries `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host`, `Forwarded`, `X-Real-IP` or `Via` is refused while the `default` account has no password: the page shows the login screen with the reason, and the API answers 401 `proxy_untrusted`. So a proxy put in front of a passwordless install is closed to other machines, not open. To fix it, set the password (`rustytavern user passwd default`) and restart with `--trust-proxy`. Requests straight from this computer, such as the desktop window, are not affected.

Do not rely on that check alone: a proxy configured to send none of those headers looks like a local browser. Set passwords before putting any proxy in front.

Only use the flag when every outside request comes through the proxy. In Docker, publish the port to the host alone (`-p 127.0.0.1:8800:8800`) and set `RUSTYTAVERN_TRUST_PROXY=1`.

What a proxy must do for RustyTavern:

- **Do not buffer the event stream.** `/api/events` is a long-lived `text/event-stream` response that carries live updates to every open tab. A proxy that buffers it makes changes appear late, in bursts or not at all. RustyTavern sends `X-Accel-Buffering: no` on that response, which nginx obeys.
- **Allow long-lived responses.** The stream stays open for as long as a tab does. RustyTavern writes a keep-alive line every 20 seconds, so an idle timeout of a minute or more is enough; longer is safer on a phone network.
- **Allow large uploads.** Character cards can be up to 64 MB, and about 86 MB through the browser extension's inbox.
- **Set `X-Forwarded-Proto`**, replacing whatever the client sent.

### Tailscale Serve

Tailscale Serve gives the machine an HTTPS address inside your tailnet (`https://<machine>.<tailnet>.ts.net`) with a certificate it manages. HTTPS certificates must be enabled for the tailnet.

```
rustytavern --trust-proxy
tailscale serve --bg 8800
```

`tailscale serve status` shows the address; `tailscale serve --https=443 off` turns it off. Serve does not buffer, sets `X-Forwarded-Proto` itself and has no upload limit to raise.

### Caddy

Caddy gets and renews a certificate for the name by itself. It streams `text/event-stream` responses without buffering, sets `X-Forwarded-Proto` (discarding a client's own) and has no default upload limit or response timeout, so nothing else is needed:

```
tavern.example.com {
    reverse_proxy 127.0.0.1:8800
}
```

With a certificate of your own instead, add `tls /path/fullchain.pem /path/privkey.pem` inside the block.

### nginx

```
server {
    listen 443 ssl;
    server_name tavern.example.com;
    ssl_certificate     /etc/ssl/tavern/fullchain.pem;
    ssl_certificate_key /etc/ssl/tavern/privkey.pem;

    client_max_body_size 100m;

    location / {
        proxy_pass http://127.0.0.1:8800;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_buffering off;
        proxy_read_timeout 1h;
        proxy_send_timeout 1h;
    }
}
```

`proxy_buffering off` is belt and braces next to the `X-Accel-Buffering` header; keep it in case another layer strips response headers. On nginx 1.25.1 or newer, add `http2 on;` so many tabs can share one connection.

## Check it

```
curl https://tavern.example.com/api/health
```

Then log in from a browser and look at the `rt_session` cookie in the developer tools: it must show `Secure`. If it does not, the proxy is not sending `X-Forwarded-Proto: https` or RustyTavern was started without `--trust-proxy`. To check the stream, open a chat on two devices and send a message on one: it must appear on the other within a second, not after a delay.

## What was tested

Checked on scratch data with a self-signed certificate: RustyTavern's own HTTPS, the nginx block above (nginx 1.24) and the Caddy block with the `tls` line (Caddy 2.6). In each, login set a `Secure` cookie, a `X-Forwarded-Proto: http` sent by the client was replaced by the proxy, and an event reached an open stream at once. nginx with buffering left on and no `X-Accel-Buffering` header delivered no event within six seconds, which is why both are set. A passwordless server started without `--trust-proxy` answered 401 `proxy_untrusted` to requests with each of the proxy headers above, and 200 without them. Tailscale Serve, and Caddy's automatic certificates, need a real tailnet or domain and are an owner checkpoint ([checkpoints.md](checkpoints.md)).

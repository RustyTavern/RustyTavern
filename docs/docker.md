# Docker and headless servers

RustyTavern runs without a window on servers, NAS boxes and Raspberry Pis. Open its address from any browser or phone.

## Headless binary

```
rustytavern --headless --host 0.0.0.0
```

Every option can also come from the environment: `RUSTYTAVERN_HOST`, `RUSTYTAVERN_PORT`, `RUSTYTAVERN_DATA_DIR`, `RUSTYTAVERN_HEADLESS=true`. A build without the desktop window (`cargo build -p rt-server --no-default-features`) is always headless and needs no GUI libraries. Without a data folder named, [the rules in desktop.md](desktop.md#where-your-data-is) decide. Name one for a service, and set `RUSTYTAVERN_DATA_DIR` in an image of your own: an empty volume mounted at `data` is not used, and the library would be lost with the container.

Listening beyond localhost requires every account to have a password. On the first start, set one for the built-in `default` account:

```
rustytavern user passwd default
```

## Docker image

The image holds only the static server binary on Chainguard's static base (about 30 MB). It runs as user 65532 and has a CA bundle but no time zone database. Data lives in `/data`.

```
docker build -t rustytavern .
docker volume create rustytavern-data
docker run --rm -it -v rustytavern-data:/data rustytavern user passwd default
docker run -d --name rustytavern -p 8800:8800 -v rustytavern-data:/data rustytavern
```

With Compose (`docker-compose.yml` in the repository root):

```
docker compose run --rm rustytavern user passwd default
docker compose up -d
```

Any command works the same way, for example importing a SillyTavern folder mounted read-only:

```
docker run --rm -v rustytavern-data:/data -v /path/to/SillyTavern:/st:ro rustytavern import-st /st
```

The container runs as an unprivileged user (uid 65532). A named volume gets the right owner automatically; for a bind mount, give that uid write access to the folder first.

For HTTPS, give RustyTavern a certificate or put it behind Tailscale Serve, Caddy or nginx: see [https.md](https.md).

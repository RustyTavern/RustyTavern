# Troubleshooting connections

## A phone times out on the LAN address

The pairing QR code opens, the phone waits, and then says the page timed out. Tailscale or the desktop itself may work fine.

A timeout means the phone's request never got an answer, so start by finding out whether it reached RustyTavern at all.

### 1. Read the console

When RustyTavern starts, it prints where other devices can open it:

```
INFO open on this computer: http://127.0.0.1:8800
INFO phones on this network open: http://192.168.1.20:8800 (Wi-Fi, home network)
INFO also listening on: http://100.101.1.2:8800 (Tailscale, VPN)
INFO also listening on: http://172.28.80.1:8800 (vEthernet (WSL), inside this computer, a phone cannot use it)
```

- If it says `other devices cannot reach this address`, it is listening on localhost only. Start it with `--host 0.0.0.0` (or `RUSTYTAVERN_HOST=0.0.0.0`).
- The first request from each new address prints `first request from a new address peer=192.168.1.42`. Open the link on the phone and watch for that line.
  - **The line appears:** the network is fine. Go to [The request arrives](#4-the-request-arrives).
  - **No line appears:** something between the phone and RustyTavern dropped the request. On Windows that is almost always the firewall. Go on to step 2.

To log every request, set `RUST_LOG` before starting:

```powershell
$env:RUST_LOG = "info,rt_server=debug,rt_engine=debug"
```

Each request is then logged with its address, path, status and time. Query strings are left out, and the pairing code never reaches the server (it is in the part of the link browsers do not send).

### 2. Is it listening on the network?

```powershell
netstat -ano | findstr :8800
```

You want `0.0.0.0:8800 ... LISTENING <pid>`, where `<pid>` is RustyTavern's (`Get-Process -Id <pid>`). `127.0.0.1:8800` means it was started without `--host 0.0.0.0`.

`Test-NetConnection 192.168.1.20 -Port 8800` from the same PC only proves it is listening: Windows does not filter traffic a computer sends to itself, so it succeeds even when the firewall blocks the phone.

### 3. Windows Firewall

**The network profile.** Windows sorts every network into Private or Public, and new networks are often Public:

```powershell
Get-NetConnectionProfile | Format-Table Name, InterfaceAlias, NetworkCategory
```

The prompt Windows shows the first time RustyTavern listens on the network has "Private networks" ticked and "Public networks" not. Accepting it adds an allow rule for Private **and a block rule for Public**. If your Wi-Fi or Ethernet shows `Public`, the phone is blocked without any message. Either mark your home network Private (Settings, Network and internet, your network, Network profile type: Private; or as administrator `Set-NetConnectionProfile -InterfaceAlias "Wi-Fi" -NetworkCategory Private`), or allow RustyTavern on Public too.

**The rules for the program.** Rules are tied to the full path of the program file:

```powershell
$rt = "C:\path\to\rustytavern.exe"
Get-NetFirewallApplicationFilter -Program $rt | Get-NetFirewallRule |
  Format-Table DisplayName, Enabled, Direction, Action, Profile
```

- A `Block` rule wins over any `Allow` rule. Closing or cancelling the prompt once creates one. Remove it in "Windows Defender Firewall with Advanced Security" (`wf.msc`, Inbound Rules, sort by Program) or with `Remove-NetFirewallRule`.
- Each path gets its own rules. `target\release\rustytavern.exe`, `target\debug\rustytavern.exe`, an installed copy and a downloaded release are four different programs to the firewall, so allowing one does not allow the others.
- To allow it by hand (as administrator):

  ```powershell
  New-NetFirewallRule -DisplayName "RustyTavern" -Direction Inbound -Action Allow `
    -Program $rt -Protocol TCP -LocalPort 8800 -Profile Private
  ```

- Security suites with their own firewall (Norton, Bitdefender, ESET, Kaspersky and others) ignore these rules and need RustyTavern allowed in their own settings.

**The network itself.** Guest Wi-Fi networks and routers with "AP isolation" or "client isolation" turned on stop devices from reaching each other. Try the phone on the main network, or from another computer on the same network.

### 4. The request arrives

If the console shows the phone's address but the phone still shows nothing useful:

- Pick another address. The pairing page lists every address on the computer, likeliest first: home networks, then VPNs, then networks inside the computer (WSL, Hyper-V, Docker, VirtualBox) that a phone cannot open. The first one is not always right, for example when a VPN or a Hyper-V switch carries the PC's traffic.
- Browsers with an HTTPS-only mode (Firefox has one) may try `https://` first. Turn it off for this address, or put RustyTavern behind HTTPS ([https.md](https.md)).

## Opening localhost through a proxy

If the browser sends all traffic to a proxy (a system proxy, a work proxy or some VPN apps), `http://127.0.0.1:8800` is sent to the proxy too, and the proxy answers that it cannot find the address. Exclude local addresses from the proxy: on Windows, Settings, Network and internet, Proxy, tick "Don't use the proxy server for local (intranet) addresses" and add `localhost;127.0.0.1;192.168.*` to the exceptions. Firefox has its own list under Settings, Network Settings, "No proxy for".

This is about a proxy between the browser and RustyTavern. A reverse proxy in front of RustyTavern (Tailscale Serve, Caddy, nginx) is covered in [https.md](https.md).

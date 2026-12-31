// SPDX-License-Identifier: AGPL-3.0-or-later
// The desktop window's page that asks which server to use.

import type { Tree } from '../types';

export const connect = {
  title: 'Choose a server',
  server: {
    title: 'Another computer',
    about: 'Open the RustyTavern server on another computer in this window. From the next start, this computer opens only the window and runs no server of its own.',
    address: 'Server address',
    unencrypted: 'This address is not encrypted: others on the network can read your password and chats. Use it only at home or over a VPN such as Tailscale.',
    connect: 'Connect',
    busy: 'Connecting…',
  },
  local: {
    title: 'This computer',
    about: 'Use the characters and chats stored on this computer.',
    use: 'Use this computer',
    back: 'Go back to this computer',
    busy: 'Starting…',
  },
  problem: {
    invalid: 'That is not a server address. Enter one such as http://192.168.1.20:8800.',
    credentials: 'Leave the user name and password out of the address. You sign in after connecting.',
    unreachable: 'Nothing answered at {address}. Check that the address is right, that RustyTavern is running there, and that this computer is on the same network or VPN.',
    timeout: '{address} took too long to answer. Check the address, and that a firewall on the server lets this computer in.',
    certificate: 'This computer does not trust the certificate of {address}. Use the exact name the certificate was made for, or install its authority on this computer, then connect again.',
    noAuthorities: 'This computer has no list of trusted certificate authorities, so {address} cannot be checked. Install the ca-certificates package on this computer, then connect again.',
    noHttps: '{address} does not answer with HTTPS. If the server has no certificate, start the address with http:// instead.',
    notRustytavern: 'Something answered at {address}, but it is not a RustyTavern server. Check the port number.',
    redirected: '{address} sends visitors to {to}. Enter that address instead.',
    notSaved: 'The choice could not be saved: {reason}. Check that the data folder can be written to, then try again.',
    localFailed: "This computer's server could not start: {reason}",
    closed: 'This page lost contact with RustyTavern. Quit it from the tray icon and start it again.',
  },
} as const satisfies Tree;

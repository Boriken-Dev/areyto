# TLS, proxies and signing in from elsewhere

`areyto serve` speaks plain HTTP on this machine until told otherwise. This page is for a node reached over a network:
TLS on its own listener, a proxy in front of it, and who may sign in from where.

The hosts below are examples: `media.example.org` is the public name, `media.lan` the node's own name on its network and
`10.0.0.1` the proxy.

## TLS on the node's own listener

```toml
[server]
listen = "0.0.0.0:8650"
tls = { certificate = "tls/fullchain.pem", key = "tls/key.pem" }
```

- `certificate` is a PEM file with the server's certificate, then its intermediates; `key` its PEM private key. Both are
  relative to the folder of `areyto.cfg`.
- On Unix the key file is refused when its group or others can open it (`chmod 600`). On Windows, set the folder's
  permissions yourself: they are not checked.
- TLS 1.2 and 1.3 are spoken, HTTP/1.1 over them. The port answers nothing over plain HTTP.
- The files are read when the server starts: restart it after renewing the certificate. `areyto check` reads them too,
  and prints `tls: yes`.
- The node also answers its item streams, and nothing else, on a free port of 127.0.0.1 without TLS: its own play
  targets read them there.

Without `tls` the listener is plain HTTP: keep it on this machine, or on a network where nobody else listens.

`areyto worker` trusts the authorities its own machine trusts. A server whose certificate a private authority issued is
trusted once that authority is added to the worker's machine (Windows: Trusted Root Certification Authorities; Debian:
`/usr/local/share/ca-certificates` and `update-ca-certificates`), and the worker started again.

## What the node asks of other servers

Downloads, map tiles, the services metadata comes from and a worker's requests to its server follow the machine they are
sent from:

- **Certificates** are checked against the authorities the machine trusts; areyto has no list of its own. A machine
  with none (a container without the `ca-certificates` package) sends no request at all, plain HTTP included, and the
  error says so. A provider that takes a `ca_file` or a `fingerprint` trusts that in their place.
- **The proxy** is the one `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` name; with none of them set, the one
  the system names (Windows' and macOS' settings; the desktop's or NetworkManager's on Linux). A system service sees
  only the variables its unit sets.
- An address on this machine is always reached straight, unless `NO_PROXY` holds `<-loopback>`. A service on the local
  network goes to the proxy too unless `NO_PROXY` names it, and one trusted by its `fingerprint` never does.
- The proxy is asked for a tunnel (`CONNECT`) for plain HTTP as well, so it must allow one to that port. Over HTTPS it
  sees the server's name and nothing else; over plain HTTP it can read what passes, a key included, as anyone on the
  way can.
- A proxy that asks for a login takes the name and password in its address (`http://name:password@proxy:3128`). Where
  the proxy is chosen by a script (PAC), it is followed on Windows; elsewhere requests fail: name the proxy in the
  variables instead.

## Behind a proxy

A node behind a proxy sees the proxy's address on every connection. Name the proxy, and the node believes what it says
of the client:

```toml
[server]
public_url = "https://media.example.org"

[access]
trusted_proxies = ["10.0.0.1"]             # addresses or networks
client_address_header = "x-forwarded-for"  # the default
certificate_header = "x-client-cert"       # none unless named
certificate_verified = false               # the default: the proxy checks no authority
```

- The headers of any other peer are ignored: its own address is the client's.
- The client's address is the last one in the header that is no trusted proxy, each with or without a port
  (`192.0.2.1:4711`, `[2001:db8::1]:4711`). When the header is missing, malformed, or names trusted proxies only, the
  address is unknown, and an unknown address is inside no network.
- `client_address_header = "forwarded"` reads the RFC 7239 `Forwarded` header: the `for` of each of its elements.
- `certificate_header` carries the client's certificate chain as base64 DER, the client's certificate first, comma
  separated (HAProxy's `ssl_c_der,base64`, Traefik), or as PEM, plain or percent-encoded (nginx's
  `$ssl_client_escaped_cert`): at most eight certificates and 16 KiB. **The proxy must delete the header from every
  request it receives** before setting its own: whoever can send it through the proxy can present any certificate.
- `certificate_verified` says the proxy checks the certificate against an authority, not only that the client holds its
  key. A pinned certificate is judged by its fingerprint and needs nothing more; matching a certificate to an account by
  [a name in it](#certificates-that-name-their-account) needs it, since without it anyone can mint a
  certificate with any name.

For HAProxy, asking for a client certificate and accepting any, since the node judges them by their fingerprints:

```text
frontend media
    bind :443 ssl crt /etc/haproxy/media.pem ca-file /etc/haproxy/clients.pem verify optional crt-ignore-err all ca-ignore-err all
    http-request del-header X-Client-Cert
    http-request del-header X-Forwarded-For
    http-request set-header X-Client-Cert %[ssl_c_der,base64] if { ssl_c_used }
    http-request set-header X-Forwarded-For %[src]
    default_backend areyto

backend areyto
    timeout tunnel 1h
    server node media.lan:8650 ssl verify required ca-file /etc/haproxy/lan-ca.pem sni str(media.lan) verifyhost media.lan
```

The event stream is a WebSocket that is pinged every 30 seconds; give it a tunnel timeout above that.

## Who may sign in from where

`[[access.sign_in_rules]]` are tried in order, and the first that applies decides. Without any, these are the rules:

| From | Methods |
| --- | --- |
| 10.0.0.0/8 and the node's own machine | password or certificate |
| anywhere else, or an unknown address | certificate |
| 10.0.0.0/8 and the node's own machine, to add a certificate | password |

A client on another private network (192.168.0.0/16, say) is anywhere else: name the network to let it use passwords.

```toml
[[access.sign_in_rules]]
allow = ["password", "certificate"]
networks = ["192.168.1.0/24", "127.0.0.0/8", "::1"]

[[access.sign_in_rules]]
allow = ["certificate"]

[[access.sign_in_rules]]
purposes = ["enrol"]
allow = ["password"]
networks = ["192.168.1.0/24"]
```

- `allow` lists the methods that sign in, each alone: `password`, `certificate`.
- `networks` and `subjects` (`account:<name>`, `group:<name>`, `person:<id>`) narrow a rule; left out, it applies to
  everyone, everywhere. A rule with `subjects` counts once the person is known.
- `purposes` are `sign_in`, `resume` (each request after it) and `enrol` (adding a certificate); `sign_in` and `resume`
  when left out.
- Where no rule applies nobody signs in, and an empty list (`sign_in_rules = []`) lets nobody sign in at all.

The rules are asked again on every request a sign-in's token makes. A sign-in made with a password at home ends the
first time it is used from outside.

Bearer keys (`areyto key`) are held to none of this: a key opens the node from anywhere it can be reached. Remove those
you do not need before a node is reachable from outside. The ticket in a stream's URL is a key to that one item for
one play of it, too: its running time twice over and an hour more, an hour for an item with none.

## How long a sign-in lasts

A sign-in is a session kept in the catalog, so every process on it sees the same ones:

```toml
[access]
sign_in_idle_s = 2592000   # it ends when not used for 30 days; each use moves its end
# sign_in_s = 43200        # the longest it lasts from when it is made, used or not
```

With both, whichever comes first; with neither, twelve hours from the sign-in. A lower `sign_in_s` also shortens the
sign-ins already given out, from when each was made. A sign-in made with a certificate never outlives the
certificate. A use is written a while after the request, at most every few minutes, never while it waits.
The browser's cookie is renewed each time the app asks who it is (`GET /api/v1/account`).

Each person sees where they are signed in (`GET /api/v1/account/sessions`: the device in a few words, where from and
when it was made and last used, when it ends unused) and ends any one of them (`DELETE
/api/v1/account/sessions/{id}`), all but this one (`POST /api/v1/sign-out?others=true`) or all
(`?everywhere=true`). Removing the account, or the certificate a sign-in was made with, ends those too, and a stream
ticket ends with the sign-in it came from.

An account of the LDAP directory is asked again by its id at most every 15 minutes, its groups with it, while the last
answer serves the requests in between. One the directory has disabled or no longer has loses every sign-in and stream
ticket. A directory that does not answer signs nobody out: its people's sign-ins stand for a day since its last answer,
then their requests are 503 `unavailable` until it answers again.

## Certificates

A certificate signs someone in when its fingerprint is pinned to their account; who issued it does not matter, and a
self-signed one will do. A pin can be added two ways:

- **By the person**, where the rules allow it: signed in, with the certificate presented through the proxy, they give
  their password again (`PUT /api/v1/account/certificates`). `GET` lists their certificates and `DELETE
  /api/v1/account/certificates/{fingerprint}` removes one.
- **By whoever runs the node**: `areyto certificate NAME --pin sha256:HEX`. A certificate presented that nobody pinned
  is on the waiting list (`areyto certificate --waiting`, or `GET /api/v1/certificates/waiting` with the right
  `manage`). Compare the fingerprint with the one the person reads you before pinning it: anyone can present a
  certificate.

An account holds at most four. A certificate past its dates is refused, pinned or not. Removing a pin ends the sign-ins
made with it, and removing an account removes its pins: an account made again under the same name starts with none.

The waiting list holds sixteen certificates, one for each address, for a week each. When it is full a new one is not
written down.

## A directory

People in an LDAP directory or Active Directory sign in with their name and password there:

```toml
[access.ldap]
url = "ldaps://directory.example.org"
ca_file = "tls/directory-ca.pem"
base = "ou=people,dc=example,dc=org"
bind = "cn=areyto,ou=services,dc=example,dc=org"
bind_password_file = "ldap.password"
user_filter = "(&(sAMAccountName={name})(memberOf=cn=media,ou=groups,dc=example,dc=org))"
```

- The keys are those of coqui-access's LDAP provider (`coqui-access-ldap`'s `LdapAccountsConfig`); a key it does not
  take is refused by name. Files are taken from the folder `areyto.cfg` is in.
- The search account (`bind`) finds the person under `base`; their password is then checked by signing in to the
  directory as them. Its own password is in a file only its owner may open, never in `areyto.cfg`.
- On a host joined to Active Directory the search can bind as the host itself, with no password at all:

  ```toml
  [access.ldap]
  url = "ldaps://dc1.ad.example.org"
  ca_file = "tls/ad-ca.pem"
  base = "dc=ad,dc=example,dc=org"
  bind_method = "gssapi"          # Kerberos as the process: KRB5_CLIENT_KTNAME=/etc/krb5.keytab
  ```

  This needs a server built with `--features coqui-access-ldap/gssapi` (the Kerberos development files and libclang
  on Unix), and a URL naming the directory server by the name Kerberos knows it by (or `server_fqdn`).
- A plain `ldap://` URL is refused unless `start_tls = true`, except on this machine.
- `user_filter` limits who signs in, as above. The groups a person has there are their groups here: grant rights to
  them (`areyto grant group:media read`). A directory group named `admin` holds every right on a new catalog.
- An account made here comes first: its name is never asked of the directory, and a person in the directory with that name
  is refused.
- A person is known by their distinguished name. One moved or renamed there is somebody new here, and one made again
  under the same distinguished name is the same person: remove their pins (`areyto certificate --remove NAME`) when
  someone leaves.

## Certificates that name their account

With a directory and a proxy that checks certificates against your own authority, a certificate need not be
pinned: rules turn what it says into a question to the directory.

```toml
[access]
certificate_header = "x-client-cert"
certificate_verified = true                # the proxy refuses what your authority did not issue

[[access.certificate_match]]
by = "name"                                # the account's name, `id` (its DN) or `filter`
template = "{subject.uid}"
issuer = ["CN=People CA,DC=example,DC=org"]   # optional: only certificates it issued, compared exactly

[[access.certificate_match]]
by = "filter"                              # needs `allow_filter_lookups = true` in [access.ldap]
template = "(userPrincipalName={san.upn})"
```

- Rules are tried in order, after pins: a pinned certificate is its account's whatever it says. A rule that finds nobody
  passes to the next; one that finds two accounts refuses the certificate.
- A template takes `{subject.cn}`, `{subject.uid}`, `{subject.dn}`, `{san.upn}`, `{san.email}`, `{serial.hex}` and the
  other names in a certificate, each with `|lower`, `|upper`, `|local` (before the `@`, with `domain` saying which realm)
  or `|last:.` (after the last dot, with `issuer`). `issuer` names are written as the server's log shows them.
- The directory decides who it is and in which groups: an account disabled there, or whose name an account here has, does
  not sign in. The sign-in ends with the certificate, with the account, and when the rules are taken out.
- Removing a pin does not shut out a certificate the rules match: disable the account, or have the proxy refuse the
  certificate (a revocation list).
- **Never with a proxy that lets unchecked certificates through**, as the HAProxy example above does for pins
  (`ca-ignore-err all`): there anyone could write a certificate naming you.

## Too many tries

Every try counts as a failure until it succeeds, before an account or the directory is asked; a try that could not be
judged (the accounts or the directory could not be asked, answered 503) counts nothing. The limits are
coqui-access-kit's, and these are their defaults:

```toml
[access.throttle]
window_s = 900          # how long a failure counts
per_account = 5         # failures from one address at one account
per_address = 10        # failures from one address, passwords and certificates counted apart
per_network = 50        # failures from one IPv6 /48
per_account_all = 100   # failures at one account from everywhere, known devices apart
per_device = 5          # failures from one known device at its account
per_unknown = 100       # failures of every client whose address is unknown, together
slow_after = 4          # failures at one account, from anywhere, after which tries wait
slow_s = 2              # how much longer each waits
slow_most_s = 30        # the longest wait
refusal_s = 2           # the least time a refusal takes, after any wait
held_most = 64          # tries waiting at once in a process; past it a try is refused at once
records_most = 10000    # addresses, networks and accounts remembered
```

Past a limit the answer is 429 and nothing else is asked, so set `per_account` below the directory's own lockout
threshold. The answer always says how long to wait (`again_in_s`, and the same number in `Retry-After`). Past
`per_account`, `per_address`, `per_device` and `held_most` it is the time until the limit lets a try through, from the
visitor's own tries. Past `per_network`, `per_account_all` or `per_unknown`, and past `per_account` for visitors counted
together (their address is unknown, or `records_most` are held and none can be dropped), it is the whole `window_s`: a
shorter time would tell when other people tried, and none at all that they did. An IPv6 client counts by its /64, and
clients whose address is unknown count as one. Accounts are remembered as digests under a key of the catalog's, never by
name. Where several processes share the catalog (PostgreSQL) they count together on a table of it; otherwise the one
process counts for itself.

A sign-in answers `device` in its `data`, a mark of the device it came from (a browser that asked for the cookie keeps
it as `__Host-areyto-device`). A password presented with it again counts against `per_device` alone: guessers elsewhere
filling `per_account_all` hold the account from everyone but the devices that signed in before. Signing out everywhere
(`POST /api/v1/sign-out?everywhere=true`) ends every sign-in of the account and makes every mark nobody's; so does
removing the account.

## What signing in answers

`GET /api/v1/sign-in`, `POST /api/v1/sign-in` and `POST /api/v1/sign-in/certificate` answer in one shape, coqui-access's
`SignInReply`, a refusal too:

```json
{"kind": "more", "methods": ["password", "certificate"], "next": false, "certificate": false}
{"kind": "done", "data": {"token": "...", "seconds": 43200, "name": "ana", "rights": ["list"], "device": "..."}}
{"kind": "refused", "reason": "too_many_attempts", "ended": false, "again_in_s": 840}
```

The first question (`GET`) answers `done` to somebody whose cookie or bearer still stands, with their name, rights and
the seconds left (`null` for a key) and no token, and sets the cookie again for those seconds. A refusal has its own
status and one of these reasons:

| Status | `reason` | Why |
| --- | --- | --- |
| 401 | `failed` | an unknown name, a wrong password, a disabled account, or one the rules want more of: never which |
| 401 | `no_certificate`, `certificate_expired`, `certificate_not_enrolled` | none came or it cannot be read; past its dates; pinned to no account that may sign in, and naming none |
| 403 | `not_offered` | the rules do not offer the method from there |
| 403 | `foreign_origin` | `?cookie=true` from another page than `public_url`'s |
| 429 | `too_many_attempts` | past a limit, above |
| 500, 503 | `unavailable` | the node could not find out: the accounts or the directory do not answer |
| 400, 406, 415 | `bad_request`, `not_acceptable`, `unsupported_media_type` | the request itself |

While a directory is set and does not answer, which names have an account of this node's own can be told: a wrong
password at one is still 401 `failed`, as the people who have one can still sign in, and any other name is 503
`unavailable`. Both take the time of a refusal.

## Browsers

A page served from `public_url` can keep its sign-in in a cookie scripts cannot read: `POST /api/v1/sign-in?cookie=true`,
or `/api/v1/sign-in/certificate?cookie=true`, sets `__Host-areyto`. It is read when a request has no `Authorization`
header, by every route and the event stream. A request that changes something, or opens the event stream, must also have
an `Origin` equal to `public_url`'s, so another site's page can do neither. The cookie works on `public_url` alone, not on
another name of the same node.

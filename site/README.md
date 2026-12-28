# assh.space

The website of assh: one prerendered page in eleven languages, English at
`/` and the others under their code (`/pt-br`, `/es`, `/zh-cn`, `/hi`, `/fr`,
`/de`, `/ja`, `/ru`, `/id`, `/ko`), built with SvelteKit 3, Svelte 5 and Tailwind CSS 4,
served by Node behind a Cloudflare Tunnel. Nothing here is part of the Rust
build.

## Develop

```sh
npm ci
npm run dev       # http://localhost:5173
npm run check     # prettier, eslint, svelte-check, vitest, build
npm start         # serves build/ like production, on 127.0.0.1:4310
```

## Layout

| Path                                         | What lives there                                                                                                                         |
| -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `src/lib/config.ts`                          | Every external address and the install command, once                                                                                     |
| `static/install.sh`                          | The installer behind `curl -fsSL https://assh.space/install.sh \| sh`                                                                    |
| `src/lib/i18n/`                              | All visible text: `types.ts` is the contract, one folder per language                                                                    |
| `src/lib/icons.ts`                           | Every icon the page draws (Lucide), by name                                                                                              |
| `src/lib/brand/mark.svg`, `scripts/icons.sh` | The logo, and the script that makes every favicon and app icon from it                                                                   |
| `src/lib/components/`                        | `layout` (header, footer, SEO, logo), `home` (page sections, the moving feature rows), `motifs` (card illustrations), `ui` (small parts) |
| `src/routes/[[lang=lang]]/`                  | The one page; `src/params.ts` accepts the codes in `src/lib/i18n/index.ts`                                                               |
| `src/lib/agents/`                            | What agents get: the page as data (`facts.ts`), as Markdown (`/index.md` in every language) and as WebMCP tools                          |
| `static/llms.txt`, `static/.well-known/`     | The summary for agents, the agent skill (its digest is tested) and the API catalog                                                       |
| `server.js`, `server/`                       | Production entry: adapter-node's handler plus security headers                                                                           |
| `deploy/`                                    | Provisioning, setup and release scripts; `remote/` runs on the server                                                                    |

Rules: text goes in `src/lib/i18n/` in every language (a test fails when
they differ in shape); to add one, copy a language folder and add it to
`locales`; routes are linked through `resolve()` and outside
addresses through `ui/Link.svelte`; no inline styles, because the page's
Content Security Policy only allows its own files. ESLint caps files at 150
lines and functions at 60.

## Deploy

The site runs as an unprivileged `assh` user with systemd user services:
`assh-site` (Node on `127.0.0.1:4310`) and `assh-tunnel` (cloudflared).
Nothing runs as root and nothing listens on a public port.

```sh
deploy/provision.sh root@HOST ~/.ssh/id_ed25519.pub   # once: user, linger, key
deploy/setup.sh assh@HOST                             # Node, cloudflared, units
deploy/deploy.sh assh@HOST                            # check, build, release
```

`deploy.sh` uploads a release to `~/site/releases/STAMP`, points
`~/site/current` at it, restarts the site and checks that it answers; if it
does not, it goes back to the previous release. The five newest releases are
kept.

### Tunnel

The tunnel is managed remotely in Cloudflare (Zero Trust → Networks →
Tunnels) with public hostnames `assh.space` and `www.assh.space` pointing to
`http://127.0.0.1:4310`, and proxied CNAME records to
`TUNNEL_ID.cfargotunnel.com`. The zone has _Always Use HTTPS_ on and a
redirect rule sending `www.assh.space/PATH` to `https://assh.space/PATH`
with a 301. Its token goes to the server through standard
input, never as an argument:

```sh
ssh assh@HOST 'umask 077; cat > ~/.config/assh-site/tunnel-token' < token-file
ssh assh@HOST 'systemctl --user restart assh-tunnel'
```

### Pinned versions

`deploy/remote/install.sh` pins Node and cloudflared by version and SHA-256.
To update, change both values there and run `deploy/setup.sh` again.

# Publishing a subdomain from Git

Two ways to publish a subdomain's HTML automatically when you push to a Git repository
(Forgejo, Gitea or GitHub). Both publish a new version, exactly like uploading a zip on the
subdomain's page: the old versions stay, and you can go back to one.

## 1. Your build job uploads it (any site, any Git server)

Best when the site has to be built first (Hugo, Jekyll, Astro, …), or the Git server can't reach
Bottleship.

1. In Bottleship: **Settings → Tolkiens → Make a token**. Choose the subdomain it may publish. Copy
   the token (it starts with `bst_` and is shown only once).
2. In your repository's settings, add it as a secret named `BOTTLESHIP_TOKEN`.
3. Add a workflow that builds the site, zips it, and sends it.

**Forgejo Actions** (`.forgejo/workflows/publish.yml`) or **GitHub Actions**
(`.github/workflows/publish.yml`), the same file works in both:

```yaml
name: Publish
on:
  push:
    branches: [main]
jobs:
  publish:
    runs-on: ubuntu-latest   # Forgejo: the label of your runner, like docker
    steps:
      - uses: actions/checkout@v4
      # Build here if your site needs it, for example:
      # - run: hugo --minify
      - run: cd public && zip -qr ../site.zip .
      - run: >
          curl --fail -H "Authorization: Bearer ${{ secrets.BOTTLESHIP_TOKEN }}"
          --data-binary @site.zip
          https://bottleship.example.com/api/sites/blog.example.com/upload
```

Replace `public` with your site's output folder, `bottleship.example.com` with Bottleship's
address, and `blog.example.com` with the subdomain's address. The job's log says
`Published: version N is live.`, or why the upload was refused.

Tokens work from anywhere, even when Bottleship's admin pages only open from home (a build job on
GitHub runs on the internet). A token stops working when the admin who made it is no longer an
admin. Restoring an older backup brings back tokens as they were then, revoked ones included:
revoke them again after a restore.

What a token can do: upload new versions of **one** subdomain. Nothing else: it can't sign in or
open any page. It works only in the `Authorization` header. Revoke it at any time on
**Settings → Tolkiens**; every use is in the activity log under your name. Ten wrong tokens from
one address stop that address for 15 minutes.

## 2. Bottleship fetches it when you push (finished sites)

First turn on **Publish from Git** in **Settings → Optional features**; it is off until you do. Way 1
(upload tokens) works either way.

Best when the repository holds the finished site (plain HTML, or a folder like `public/` that is
committed).

1. On the subdomain's page in Bottleship: **Publish from Git**. Choose the Git server, type the
   repository's address (`https://git.example.com/sam/blog` or `https://github.com/sam/blog`),
   the branch, and the folder with the site (empty for the top). For a private repository, add
   a token from the Git server that can only read it.
2. **Save and show the webhook**: Bottleship shows the webhook address and a secret, once.
3. In the repository: **Settings → Webhooks → Add webhook** (Forgejo: the "Forgejo" kind), paste
   the address and the secret, content type `application/json`, push events only.
4. Push. Or press **Publish now** on the subdomain's page.

Bottleship checks every webhook's signature with the secret and ignores pushes to other branches.
It downloads the branch as a zip from the Git server's API (GitHub: through its own download
address), takes the folder, and publishes it. The subdomain's page shows how the last publish went.

An unchanged branch (a webhook sent twice, a second press of Publish now) isn't published again,
so your older versions stay ready to go back to. A read token for a Forgejo on plain `http://`
crosses your network unencrypted: use `https://` if you can.

**The Git server must be able to reach Bottleship** for the webhook. A Forgejo at home can; GitHub
can only if Bottleship is reachable from the internet. If it can't, use way 1, or press
**Publish now**.

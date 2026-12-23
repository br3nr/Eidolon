# Eidolon Addon Protocol (`manifest.json`) & OPDS

Eidolon supports two open, content-agnostic catalog protocols so you can connect public-domain libraries, self-hosted book/manga servers (Calibre-Web, Komga, Kavita), or indie/OC creator feeds without baking any site-specific scrapers or third-party runtimes into the Kobo binary.

---

## 1. Configuring Providers on Your Kobo Sage

Providers are stored in a plain JSON file on your device:

```text
/mnt/onboard/.adds/eidolon/addons.json
```

Plug your Kobo Sage into your computer (or edit via SSH) and add any `Opds` or `Manifest` entry:

```json
{
  "providers": [
    {
      "id": "standard-ebooks",
      "name": "Standard Ebooks",
      "kind": "Opds",
      "url": "https://standardebooks.org/feeds/opds/new-releases",
      "description": "Free public-domain EPUB editions.",
      "enabled": true
    },
    {
      "id": "my-indie-feed",
      "name": "My Self-Hosted Catalog",
      "kind": "Manifest",
      "url": "https://example.com/eidolon/manifest.json",
      "description": "Custom Stremio-style JSON catalog.",
      "enabled": true
    }
  ]
}
```

Downloaded books and manga are saved to `/mnt/onboard/Downloads/Eidolon/` and indexed into your SQLite library automatically.

---

## 2. Eidolon Stremio-Style HTTP JSON Spec (`kind: "Manifest"`)

Any stateless HTTP/HTTPS server exposing the following JSON endpoints works directly with Eidolon:

### `GET <base>/manifest.json`

```json
{
  "id": "org.example.catalog",
  "name": "Example Indie Catalog",
  "version": "1.0.0",
  "description": "Creator-published books and manga.",
  "catalogs": [
    { "type": "books", "id": "featured", "name": "Featured Releases" },
    { "type": "manga", "id": "latest", "name": "Latest Volumes" }
  ]
}
```

### `GET <base>/catalog/<type>/<id>.json`

```json
{
  "metas": [
    {
      "id": "vol-01",
      "title": "Starlight Drifter Vol. 1",
      "author": "Jane Creator",
      "format": "CBZ",
      "description": "Original sci-fi comic released under CC-BY.",
      "download_url": "/files/starlight-drifter-v1.cbz"
    }
  ]
}
```

### `GET <base>/download/<type>/<id>.json` *(optional if `download_url` is omitted above)*

```json
{
  "files": [
    {
      "filename": "starlight-drifter-v1.cbz",
      "format": "CBZ",
      "url": "https://cdn.example.com/starlight-drifter-v1.cbz"
    }
  ]
}
```

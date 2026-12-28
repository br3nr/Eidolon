#!/usr/bin/env python3
"""
Eidolon Manga Prep — Calibre-free KCC + Metadata + Cover + Volume Bundler
for Kobo Sage (1440x1920, 300 PPI Carta 1200).

Fetches rich series & per-volume metadata (AniList + Wikipedia + MangaDex),
bundles loose post-volume chapters into official tankobon volume boundaries,
runs Kindle Comic Converter (KCC v13) with optimal Kobo Sage settings, and
injects complete EPUB3 + Kobo/Calibre series OPF metadata and cover tags.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import datetime
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.parse
import xml.etree.ElementTree as ET
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Optional

import requests
from natsort import natsorted

USER_AGENT = "EidolonMangaPrep/1.0 (https://github.com/br3nr/Eidolon)"
IMAGE_EXTS = {".jpg", ".jpeg", ".png", ".webp", ".gif", ".bmp"}


@dataclass
class VolumeMeta:
    number: int
    title: str = ""
    release_date: str = ""
    isbn: str = ""
    summary: str = ""
    chapters: list[int] = field(default_factory=list)
    chapter_titles: list[str] = field(default_factory=list)
    cover_url: Optional[str] = None


@dataclass
class SeriesMeta:
    title: str
    author: str = "Unknown Author"
    publisher: str = "VIZ Media"
    description: str = ""
    genres: list[str] = field(default_factory=list)
    start_year: Optional[int] = None
    volumes: dict[int, VolumeMeta] = field(default_factory=dict)


@dataclass
class BuildJob:
    volume_num: int
    source_files: list[Path]  # 1 file for tankobon, N files for bundled loose chapters
    is_bundled: bool
    chapters_label: str = ""


def http_session() -> requests.Session:
    s = requests.Session()
    s.headers.update({"User-Agent": USER_AGENT})
    return s


def clean_wiki_markup(text: str) -> str:
    """Strip MediaWiki templates, refs, and link syntax into crisp plain prose."""
    if not text:
        return ""
    s = re.sub(r"<!--[\s\S]*?-->", "", text)
    s = re.sub(r"<ref[^>]*/>", "", s)
    s = re.sub(r"<ref[^>]*>[\s\S]*?</ref>", "", s)
    # {{nihongo|"Title"|JP|"Romaji"}} -> Title
    s = re.sub(r"\{\{nihongo\|([^|{}]+)[^{}]*\}\}", r"\1", s, flags=re.I)
    # {{nowrap|...}} -> ...
    s = re.sub(r"\{\{nowrap\|([^{}]+)\}\}", r"\1", s, flags=re.I)
    # Remove any other simple templates
    for _ in range(3):
        s = re.sub(r"\{\{[^{}]*\}\}", "", s)
    # [[Target|Label]] -> Label, [[Link]] -> Link
    s = re.sub(r"\[\[[^|\]]+\|([^\]]+)\]\]", r"\1", s)
    s = re.sub(r"\[\[([^\]]+)\]\]", r"\1", s)
    s = re.sub(r"'{2,5}", "", s)
    s = html.unescape(s)
    s = re.sub(r"\s+", " ", s).strip()
    return s


def parse_date_to_iso(raw: str) -> str:
    s = clean_wiki_markup(raw).strip(" —-\u2014\u2013")
    if not s:
        return ""
    for fmt in ("%B %d, %Y", "%b %d, %Y", "%d %B %Y", "%Y-%m-%d", "%B %Y", "%Y"):
        try:
            dt = datetime.datetime.strptime(s, fmt)
            if fmt == "%Y":
                return f"{dt.year:04d}-01-01"
            if fmt == "%B %Y":
                return f"{dt.year:04d}-{dt.month:02d}-01"
            return dt.strftime("%Y-%m-%d")
        except ValueError:
            continue
    m = re.search(r"(\d{4})", s)
    return f"{m.group(1)}-01-01" if m else ""


def fetch_anilist(sess: requests.Session, series_name: str) -> dict[str, Any]:
    query = """
    query ($search: String) {
      Media(search: $search, type: MANGA) {
        id
        title { romaji english native }
        description(asHtml: false)
        genres
        startDate { year month day }
        volumes
        staff(perPage: 10) {
          edges { role node { name { full } } }
        }
      }
    }
    """
    try:
        r = sess.post(
            "https://graphql.anilist.co",
            json={"query": query, "variables": {"search": series_name}},
            timeout=20,
        )
        r.raise_for_status()
        return r.json().get("data", {}).get("Media") or {}
    except Exception as exc:
        print(f"[meta] AniList lookup skipped ({exc})", file=sys.stderr)
        return {}


def fetch_mangadex_covers(sess: requests.Session, series_name: str) -> dict[int, str]:
    """Fetch official per-volume cover URLs from MangaDex public API (preferring highest quality)."""
    covers: dict[int, str] = {}
    try:
        r = sess.get(
            "https://api.mangadex.org/manga",
            params={"title": series_name, "limit": 8},
            timeout=20,
        )
        r.raise_for_status()
        data = r.json().get("data", [])
        manga_id = None
        low = series_name.lower().strip()
        for item in data:
            titles = item.get("attributes", {}).get("title", {})
            if any(v.lower().strip() == low for v in titles.values()):
                manga_id = item["id"]
                break
        if not manga_id and data:
            manga_id = data[0]["id"]
        if not manga_id:
            return covers

        offset = 0
        # Prefer English covers when available, otherwise Japanese original tankobon covers
        best_priority: dict[int, int] = {}
        while True:
            cr = sess.get(
                "https://api.mangadex.org/cover",
                params={"manga[]": manga_id, "limit": 100, "offset": offset},
                timeout=20,
            )
            cr.raise_for_status()
            payload = cr.json()
            items = payload.get("data", [])
            if not items:
                break
            for c in items:
                attr = c.get("attributes", {})
                vol_str = (attr.get("volume") or "").strip()
                fname = attr.get("fileName")
                if not vol_str or not fname or not vol_str.isdigit():
                    continue
                vnum = int(vol_str)
                locale = (attr.get("locale") or "").lower()
                prio = 3 if locale == "en" else (2 if locale == "ja" else 1)
                if prio > best_priority.get(vnum, 0):
                    best_priority[vnum] = prio
                    covers[vnum] = f"https://uploads.mangadex.org/covers/{manga_id}/{fname}"
            offset += len(items)
            if offset >= payload.get("total", 0):
                break
    except Exception as exc:
        print(f"[meta] MangaDex cover lookup warning ({exc})", file=sys.stderr)
    return covers


def extract_balanced_templates(text: str, prefix: str) -> list[str]:
    """Extract balanced `{{prefix ...}}` MediaWiki template blocks."""
    out: list[str] = []
    idx = 0
    needle = "{{" + prefix
    while True:
        pos = text.find(needle, idx)
        if pos == -1:
            break
        # Skip /header and /footer variants
        after = text[pos + len(needle) : pos + len(needle) + 1]
        if after == "/":
            idx = pos + len(needle)
            continue
        depth = 0
        i = pos
        n = len(text)
        while i < n - 1:
            two = text[i : i + 2]
            if two == "{{":
                depth += 1
                i += 2
            elif two == "}}":
                depth -= 1
                i += 2
                if depth == 0:
                    out.append(text[pos:i])
                    break
            else:
                i += 1
        idx = i if i > pos else pos + len(needle)
    return out


def parse_wiki_field(block: str, field_name: str) -> str:
    """Extract a top-level `| field_name = value` from a `{{Graphic novel list}}` block."""
    pat = re.compile(rf"^\|\s*{re.escape(field_name)}\s*=\s*", re.M)
    m = pat.search(block)
    if not m:
        return ""
    start = m.end()
    # Read until the next top-level `|` at brace depth 0 (inside the outer template) or end `}}`
    depth = 0
    i = start
    n = len(block) - 2  # exclude outer `}}`
    while i < n:
        two = block[i : i + 2]
        if two == "{{" or two == "[[":
            depth += 1
            i += 2
            continue
        if two == "}}" or two == "]]":
            depth = max(0, depth - 1)
            i += 2
            continue
        if depth == 0 and block[i] == "\n" and i + 1 < n and block[i + 1] == "|":
            break
        i += 1
    return block[start:i].strip()


def fetch_wikipedia_volumes(sess: requests.Session, series_name: str) -> dict[int, VolumeMeta]:
    """Fetch per-volume titles, release dates, ISBNs, chapters, and synopses from Wikipedia."""
    volumes: dict[int, VolumeMeta] = {}
    try:
        titles_to_fetch: list[str] = []
        for q in (f"List of {series_name} chapters", f"List of {series_name} volumes"):
            r = sess.get(
                "https://en.wikipedia.org/w/api.php",
                params={"action": "opensearch", "search": q, "limit": 12, "format": "json"},
                timeout=20,
            )
            r.raise_for_status()
            for t in r.json()[1]:
                if t not in titles_to_fetch and series_name.lower() in t.lower():
                    titles_to_fetch.append(t)

        if not titles_to_fetch:
            return volumes

        # Fetch in batches of 5 pages
        for i in range(0, len(titles_to_fetch), 5):
            batch = titles_to_fetch[i : i + 5]
            r = sess.get(
                "https://en.wikipedia.org/w/api.php",
                params={
                    "action": "query",
                    "titles": "|".join(batch),
                    "prop": "revisions",
                    "rvprop": "content",
                    "rvslots": "main",
                    "format": "json",
                },
                timeout=25,
            )
            r.raise_for_status()
            for page in r.json().get("query", {}).get("pages", {}).values():
                revs = page.get("revisions") or []
                if not revs:
                    continue
                txt = revs[0].get("slots", {}).get("main", {}).get("*", "")
                for block in extract_balanced_templates(txt, "Graphic novel list"):
                    vn_raw = clean_wiki_markup(parse_wiki_field(block, "VolumeNumber"))
                    if not vn_raw.isdigit():
                        continue
                    vnum = int(vn_raw)

                    en_title = clean_wiki_markup(parse_wiki_field(block, "LicensedTitle"))
                    tr_title = clean_wiki_markup(parse_wiki_field(block, "TranslitTitle"))
                    raw_title = clean_wiki_markup(parse_wiki_field(block, "Title"))
                    vtitle = (en_title or raw_title or tr_title).strip(' "“”')

                    en_date = parse_date_to_iso(parse_wiki_field(block, "LicensedRelDate"))
                    jp_date = parse_date_to_iso(parse_wiki_field(block, "OriginalRelDate"))
                    rel_date = en_date or jp_date

                    en_isbn = clean_wiki_markup(parse_wiki_field(block, "LicensedISBN"))
                    jp_isbn = clean_wiki_markup(parse_wiki_field(block, "OriginalISBN"))
                    isbn = (en_isbn or jp_isbn).strip(" —-\u2014\u2013")

                    summary = clean_wiki_markup(parse_wiki_field(block, "Summary"))

                    # Parse numbered chapter lists across ChapterList / ChapterListCol1 / ChapterListCol2
                    chapters: list[int] = []
                    chap_titles: list[str] = []
                    for col_field in ("ChapterList", "ChapterListCol1", "ChapterListCol2"):
                        col_raw = parse_wiki_field(block, col_field)
                        if not col_raw:
                            continue
                        start_m = re.search(r"start\s*=\s*(\d+)", col_raw)
                        cur_ch = int(start_m.group(1)) if start_m else None
                        # Lines beginning with `|` inside {{Numbered list|start=N ...}}
                        for line in col_raw.splitlines():
                            ls = line.strip()
                            if not ls.startswith("|") or ls.startswith("|start"):
                                continue
                            entry = ls[1:].strip()
                            if not entry or entry.startswith("}}"):
                                continue
                            # Extract English chapter title from {{nihongo|"Title"|...}} or "..."
                            qm = re.search(r'"([^"]+)"', entry)
                            ctitle = clean_wiki_markup(qm.group(1) if qm else entry).strip(' "')
                            if cur_ch is not None:
                                chapters.append(cur_ch)
                                chap_titles.append(f"{cur_ch}. {ctitle}" if ctitle else f"Chapter {cur_ch}")
                                cur_ch += 1

                    # Prefer richer entry if duplicate across pages
                    prev = volumes.get(vnum)
                    if prev is None or (len(vtitle) > len(prev.title)) or (len(chapters) > len(prev.chapters)):
                        volumes[vnum] = VolumeMeta(
                            number=vnum,
                            title=vtitle,
                            release_date=rel_date,
                            isbn=isbn,
                            summary=summary,
                            chapters=chapters,
                            chapter_titles=chap_titles,
                        )
    except Exception as exc:
        print(f"[meta] Wikipedia volume lookup warning ({exc})", file=sys.stderr)
    return volumes


def fetch_full_metadata(
    series_name: str, cache_path: Path, refresh: bool = False
) -> SeriesMeta:
    if cache_path.exists() and not refresh:
        raw = json.loads(cache_path.read_text(encoding="utf-8"))
        vols = {
            int(k): VolumeMeta(**v)
            for k, v in raw.get("volumes", {}).items()
        }
        return SeriesMeta(
            title=raw["title"],
            author=raw.get("author", "Unknown Author"),
            publisher=raw.get("publisher", "VIZ Media"),
            description=raw.get("description", ""),
            genres=raw.get("genres", []),
            start_year=raw.get("start_year"),
            volumes=vols,
        )

    sess = http_session()
    print(f"[meta] Fetching series metadata & volume catalog for '{series_name}'...")
    al = fetch_anilist(sess, series_name)
    wiki_vols = fetch_wikipedia_volumes(sess, series_name)
    md_covers = fetch_mangadex_covers(sess, series_name)

    canonical_title = (
        (al.get("title") or {}).get("english")
        or (al.get("title") or {}).get("romaji")
        or series_name
    )
    if canonical_title.isupper():
        canonical_title = series_name

    author = "Unknown Author"
    for edge in (al.get("staff") or {}).get("edges", []):
        role = (edge.get("role") or "").lower()
        name = (edge.get("node") or {}).get("name", {}).get("full") or ""
        if "story" in role and name:
            # Normalize romaji Eiichirou -> Eiichiro for clean display
            author = name.replace("Eiichirou Oda", "Eiichiro Oda")
            break

    desc = re.sub(r"<[^>]+>", "", al.get("description") or "")
    desc = html.unescape(re.sub(r"\s+", " ", desc)).strip()
    genres = list(dict.fromkeys(["Manga"] + (al.get("genres") or [])))
    start_year = (al.get("startDate") or {}).get("year")

    # Merge MangaDex covers into volume metadata
    all_vnums = sorted(set(wiki_vols.keys()) | set(md_covers.keys()))
    merged: dict[int, VolumeMeta] = {}
    for vn in all_vnums:
        vm = wiki_vols.get(vn) or VolumeMeta(number=vn)
        if vn in md_covers:
            vm.cover_url = md_covers[vn]
        merged[vn] = vm

    meta = SeriesMeta(
        title=canonical_title,
        author=author,
        publisher="VIZ Media",
        description=desc,
        genres=genres,
        start_year=start_year,
        volumes=merged,
    )

    cache_path.parent.mkdir(parents=True, exist_ok=True)
    serializable = {
        "title": meta.title,
        "author": meta.author,
        "publisher": meta.publisher,
        "description": meta.description,
        "genres": meta.genres,
        "start_year": meta.start_year,
        "volumes": {
            str(k): {
                "number": v.number,
                "title": v.title,
                "release_date": v.release_date,
                "isbn": v.isbn,
                "summary": v.summary,
                "chapters": v.chapters,
                "chapter_titles": v.chapter_titles,
                "cover_url": v.cover_url,
            }
            for k, v in sorted(meta.volumes.items())
        },
    }
    cache_path.write_text(json.dumps(serializable, indent=2, ensure_ascii=False), encoding="utf-8")
    print(
        f"[meta] Cached {len(meta.volumes)} volumes "
        f"({sum(1 for v in meta.volumes.values() if v.title)} titled, "
        f"{sum(1 for v in meta.volumes.values() if v.cover_url)} official covers) -> {cache_path}"
    )
    return meta


def discover_jobs(input_dir: Path, meta: SeriesMeta, bundle_chapters: bool = True) -> list[BuildJob]:
    """Scan `input_dir` for tankobon CBZs (`vNNN`) and loose chapters (`NNNN`), building ordered jobs."""
    cbzs = sorted(p for p in input_dir.iterdir() if p.is_file() and p.suffix.lower() == ".cbz" and not p.name.startswith("."))
    vol_re = re.compile(r"\bv(?:ol\.?\s*)?0*(\d+)\b", re.I)
    ch_re = re.compile(r"(?:^|\s)(?:c(?:h\.?\s*)?)?0*(\d{3,4})(?:\s|\(|$)", re.I)

    jobs: list[BuildJob] = []
    seen_vols: set[int] = set()
    loose_chapters: list[tuple[int, Path]] = []

    for p in cbzs:
        m = vol_re.search(p.stem)
        if m:
            vnum = int(m.group(1))
            seen_vols.add(vnum)
            jobs.append(BuildJob(volume_num=vnum, source_files=[p], is_bundled=False))
            continue
        cm = ch_re.search(p.stem)
        if cm:
            loose_chapters.append((int(cm.group(1)), p))

    if bundle_chapters and loose_chapters:
        loose_chapters.sort(key=lambda t: t[0])
        max_existing_vol = max(seen_vols) if seen_vols else 0

        # Build chapter -> official volume map from Wikipedia metadata for volumes > max_existing_vol
        ch_to_vol: dict[int, int] = {}
        for vnum, vm in sorted(meta.volumes.items()):
            if vnum > max_existing_vol and vm.chapters:
                for ch in vm.chapters:
                    ch_to_vol[ch] = vnum

        grouped: dict[int, list[tuple[int, Path]]] = {}
        unassigned: list[tuple[int, Path]] = []
        for ch_num, path in loose_chapters:
            if ch_num in ch_to_vol:
                grouped.setdefault(ch_to_vol[ch_num], []).append((ch_num, path))
            else:
                unassigned.append((ch_num, path))

        # Assign any remaining chapters in 11-chapter tankobon chunks
        next_vol = max([max_existing_vol] + list(grouped.keys())) + 1
        for i in range(0, len(unassigned), 11):
            chunk = unassigned[i : i + 11]
            grouped[next_vol] = chunk
            next_vol += 1

        for vnum in sorted(grouped.keys()):
            items = sorted(grouped[vnum], key=lambda t: t[0])
            c_min, c_max = items[0][0], items[-1][0]
            jobs.append(
                BuildJob(
                    volume_num=vnum,
                    source_files=[p for _, p in items],
                    is_bundled=True,
                    chapters_label=f"Ch. {c_min}–{c_max}",
                )
            )

    jobs.sort(key=lambda j: j.volume_num)
    return jobs


def download_cover(sess: requests.Session, url: str, dest: Path) -> Optional[Path]:
    if dest.exists() and dest.stat().st_size > 2048:
        return dest
    try:
        r = sess.get(url, timeout=25)
        r.raise_for_status()
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(r.content)
        return dest
    except Exception as exc:
        print(f"[cover] Failed to download {url}: {exc}", file=sys.stderr)
        return None


def extract_or_fetch_cover(
    job: BuildJob, vm: VolumeMeta, covers_dir: Path, sess: requests.Session
) -> Optional[Path]:
    """
    Ensure every volume has a cached cover in `covers_dir/vNNN.jpg`:
    - For official VIZ tankobon CBZs (`p000`), extract the embedded high-res English cover.
    - For bundled post-v111 volumes (or any volume missing `p000`), download the official
      MangaDex tankobon cover.
    """
    dest = covers_dir / f"v{job.volume_num:03d}.jpg"
    if dest.exists() and dest.stat().st_size > 4096:
        return dest

    if not job.is_bundled and job.source_files:
        try:
            with zipfile.ZipFile(job.source_files[0], "r") as zf:
                names = [
                    n for n in zf.namelist()
                    if not n.startswith("__MACOSX") and Path(n).suffix.lower() in IMAGE_EXTS
                ]
                # Prefer explicit p000 / cover entry
                p000 = [n for n in names if re.search(r"(?:^|[^0-9])p000(?:[^0-9]|$)|cover", n, re.I)]
                pick = natsorted(p000)[0] if p000 else (natsorted(names)[0] if names else None)
                if pick:
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_bytes(zf.read(pick))
                    return dest
        except Exception:
            pass

    if vm.cover_url:
        return download_cover(sess, vm.cover_url, dest)
    return None


def build_comicinfo_xml(series: SeriesMeta, vm: VolumeMeta, job: BuildJob) -> str:
    vol_title = vm.title or (job.chapters_label if job.is_bundled else f"Volume {job.volume_num}")
    summary_parts = []
    if vm.summary:
        summary_parts.append(vm.summary)
    elif series.description:
        summary_parts.append(series.description)
    if vm.chapter_titles:
        summary_parts.append("Chapters: " + "; ".join(vm.chapter_titles))
    elif job.chapters_label:
        summary_parts.append(f"Collected chapters: {job.chapters_label}")
    full_summary = "\n\n".join(summary_parts)

    root = ET.Element("ComicInfo")
    ET.SubElement(root, "Title").text = vol_title
    ET.SubElement(root, "Series").text = series.title
    ET.SubElement(root, "Number").text = str(job.volume_num)
    ET.SubElement(root, "Volume").text = str(job.volume_num)
    ET.SubElement(root, "Summary").text = full_summary
    ET.SubElement(root, "Writer").text = series.author
    ET.SubElement(root, "Penciller").text = series.author
    ET.SubElement(root, "Publisher").text = series.publisher
    if series.genres:
        ET.SubElement(root, "Genre").text = ", ".join(series.genres)
    ET.SubElement(root, "LanguageISO").text = "en"
    ET.SubElement(root, "Manga").text = "YesAndRightToLeft"
    if vm.release_date:
        parts = vm.release_date.split("-")
        if len(parts) >= 1 and parts[0].isdigit():
            ET.SubElement(root, "Year").text = str(int(parts[0]))
        if len(parts) >= 2 and parts[1].isdigit():
            ET.SubElement(root, "Month").text = str(int(parts[1]))
        if len(parts) >= 3 and parts[2].isdigit():
            ET.SubElement(root, "Day").text = str(int(parts[2]))

    return '<?xml version="1.0" encoding="utf-8"?>\n' + ET.tostring(root, encoding="unicode")


def stage_input_folder(
    job: BuildJob,
    series: SeriesMeta,
    vm: VolumeMeta,
    cover_path: Optional[Path],
    stage_dir: Path,
) -> Path:
    """
    Prepare an extracted clean folder for KCC:
    - Guarantees natural page ordering (`p000` cover first!).
    - For bundled chapters, merges all chapters cleanly with official cover at `0000_cover.jpg`.
    - Writes rich `ComicInfo.xml`.
    """
    stage_dir.mkdir(parents=True, exist_ok=True)
    seq = 1

    if job.is_bundled:
        if cover_path and cover_path.exists():
            ext = cover_path.suffix.lower() or ".jpg"
            shutil.copy2(cover_path, stage_dir / f"0000_cover{ext}")
        for ch_idx, cbz_path in enumerate(job.source_files, start=1):
            with zipfile.ZipFile(cbz_path, "r") as zf:
                imgs = natsorted(
                    n for n in zf.namelist()
                    if not n.startswith("__MACOSX")
                    and not n.endswith("/")
                    and Path(n).suffix.lower() in IMAGE_EXTS
                )
                for p_idx, member in enumerate(imgs):
                    ext = Path(member).suffix.lower()
                    out_name = f"c{ch_idx:03d}_p{p_idx:04d}_{seq:05d}{ext}"
                    (stage_dir / out_name).write_bytes(zf.read(member))
                    seq += 1
    else:
        src = job.source_files[0]
        with zipfile.ZipFile(src, "r") as zf:
            imgs = natsorted(
                n for n in zf.namelist()
                if not n.startswith("__MACOSX")
                and not n.endswith("/")
                and Path(n).suffix.lower() in IMAGE_EXTS
            )
            has_p000 = any(re.search(r"(?:^|[^0-9])p000(?:[^0-9]|$)|cover", n, re.I) for n in imgs)
            if not has_p000 and cover_path and cover_path.exists():
                ext = cover_path.suffix.lower() or ".jpg"
                shutil.copy2(cover_path, stage_dir / f"0000_cover{ext}")
            # Put p000 explicitly first in filename sort order
            ordered = sorted(
                imgs,
                key=lambda n: (0 if re.search(r"(?:^|[^0-9])p000(?:[^0-9]|$)", n, re.I) else 1),
            )
            for member in ordered:
                ext = Path(member).suffix.lower()
                out_name = f"{seq:05d}{ext}"
                (stage_dir / out_name).write_bytes(zf.read(member))
                seq += 1

    (stage_dir / "ComicInfo.xml").write_text(
        build_comicinfo_xml(series, vm, job), encoding="utf-8"
    )
    return stage_dir


def sanitize_filename(name: str) -> str:
    cleaned = re.sub(r'[<>:"/\\|?*]', "", name)
    cleaned = re.sub(r"\s+", " ", cleaned).strip(" .")
    return cleaned[:140]


def enrich_kepub_opf(
    kepub_path: Path, series: SeriesMeta, vm: VolumeMeta, job: BuildJob
) -> None:
    """
    Post-process KCC's `.kepub.epub` `content.opf` to inject complete Calibre-free
    EPUB3 + Kobo series metadata, ISBN, release date, publisher, subjects, and synopsis,
    while preserving 100% of KCC's fixed-layout XHTML/CSS/image pages untouched.
    """
    vol_subtitle = vm.title or (job.chapters_label if job.is_bundled else "")
    full_title = (
        f"{series.title}, Vol. {job.volume_num:03d}: {vol_subtitle}"
        if vol_subtitle
        else f"{series.title}, Vol. {job.volume_num:03d}"
    )
    summary_parts = []
    if vm.summary:
        summary_parts.append(vm.summary)
    elif series.description:
        summary_parts.append(series.description)
    if vm.chapter_titles:
        summary_parts.append("Chapters: " + "; ".join(vm.chapter_titles))
    elif job.chapters_label:
        summary_parts.append(f"Chapters: {job.chapters_label}")
    full_summary = "\n\n".join(summary_parts)

    tmp_path = kepub_path.with_suffix(".enriching.tmp")
    with zipfile.ZipFile(kepub_path, "r") as zin, zipfile.ZipFile(tmp_path, "w") as zout:
        for item in zin.infolist():
            data = zin.read(item.filename)
            if item.filename.lower().endswith(".opf"):
                xml_str = data.decode("utf-8", errors="replace")
                xml_str = patch_opf_xml(xml_str, full_title, series, vm, job, full_summary)
                data = xml_str.encode("utf-8")

            # Keep `mimetype` stored uncompressed per EPUB spec
            if item.filename == "mimetype":
                zout.writestr(item, data, compress_type=zipfile.ZIP_STORED)
            else:
                zout.writestr(item, data, compress_type=item.compress_type)

    os.replace(tmp_path, kepub_path)


def patch_opf_xml(
    xml_str: str,
    full_title: str,
    series: SeriesMeta,
    vm: VolumeMeta,
    job: BuildJob,
    full_summary: str,
) -> str:
    """Cleanly replace/augment `<metadata>...</metadata>` inside KCC's OPF XML."""
    esc = html.escape

    # Ensure xmlns:opf exists on <package ...> so opf:role attributes are valid XML
    if "xmlns:opf=" not in xml_str:
        xml_str = re.sub(
            r"<package\b",
            '<package xmlns:opf="http://www.idpf.org/2007/opf"',
            xml_str,
            count=1,
        )

    m = re.search(r"(<metadata\b[^>]*>)([\s\S]*?)(</metadata>)", xml_str)
    if not m:
        return xml_str
    open_tag, inner, close_tag = m.group(1), m.group(2), m.group(3)

    # Strip multi-line elements KCC emits that we rewrite cleanly below
    cleaned = re.sub(
        r"<dc:(?:title|creator|publisher|description|subject|date|language)\b[^>]*>[\s\S]*?</dc:(?:title|creator|publisher|description|subject|date|language)>",
        "",
        inner,
        flags=re.I,
    )
    cleaned = re.sub(
        r"<meta\b[^>]*(?:calibre:series|belongs-to-collection|collection-type|group-position)[^>]*>[\s\S]*?</meta>",
        "",
        cleaned,
        flags=re.I,
    )
    cleaned = re.sub(
        r"<meta\b[^>]*(?:calibre:series|belongs-to-collection|collection-type|group-position)[^>]*/>",
        "",
        cleaned,
        flags=re.I,
    )

    keep_lines: list[str] = [line for line in cleaned.splitlines() if line.strip()]

    # Ensure `<meta name="cover" content="cover"/>` exists if a cover manifest item exists
    has_cover_meta = any('name="cover"' in l for l in keep_lines)
    cover_id_m = re.search(r'<item\b[^>]*id="([^"]*cover[^"]*)"', xml_str, re.I)
    if not has_cover_meta and cover_id_m:
        keep_lines.append(f'    <meta name="cover" content="{esc(cover_id_m.group(1))}"/>')

    extra: list[str] = [
        f"    <dc:title>{esc(full_title)}</dc:title>",
        f'    <dc:creator id="creator" opf:role="aut">{esc(series.author)}</dc:creator>',
        f"    <dc:publisher>{esc(series.publisher)}</dc:publisher>",
        "    <dc:language>en</dc:language>",
    ]
    if vm.release_date:
        extra.append(f"    <dc:date>{esc(vm.release_date)}</dc:date>")
    if vm.isbn:
        extra.append(f'    <dc:identifier opf:scheme="ISBN">{esc(vm.isbn)}</dc:identifier>')
    if full_summary:
        extra.append(f"    <dc:description>{esc(full_summary)}</dc:description>")
    for g in series.genres:
        extra.append(f"    <dc:subject>{esc(g)}</dc:subject>")

    # EPUB 3 collection + Kobo/Calibre series metadata (zero Calibre app needed!)
    extra.extend(
        [
            f'    <meta property="belongs-to-collection" id="series">{esc(series.title)}</meta>',
            '    <meta refines="#series" property="collection-type">series</meta>',
            f'    <meta refines="#series" property="group-position">{job.volume_num}</meta>',
            f'    <meta name="calibre:series" content="{esc(series.title)}"/>',
            f'    <meta name="calibre:series_index" content="{job.volume_num}"/>',
        ]
    )

    new_inner = "\n" + "\n".join(extra + keep_lines) + "\n  "
    out_xml = xml_str[: m.start()] + open_tag + new_inner + close_tag + xml_str[m.end() :]
    # Strict XML well-formedness check on every generated OPF!
    ET.fromstring(out_xml)
    return out_xml


def convert_single_job(
    job: BuildJob,
    series: SeriesMeta,
    out_series_dir: Path,
    covers_dir: Path,
    kcc_python: Path,
    kcc_script: Path,
    profile: str,
    jpeg_quality: int,
    overwrite: bool,
) -> tuple[int, str, float, Optional[Path]]:
    t0 = time.monotonic()
    vm = series.volumes.get(job.volume_num) or VolumeMeta(number=job.volume_num)
    vol_subtitle = vm.title or (job.chapters_label if job.is_bundled else "")
    base_name = (
        f"{series.title} - Vol. {job.volume_num:03d} - {vol_subtitle}"
        if vol_subtitle
        else f"{series.title} - Vol. {job.volume_num:03d}"
    )
    safe_stem = sanitize_filename(base_name)
    final_path = out_series_dir / f"{safe_stem}.kepub.epub"

    if final_path.exists() and not overwrite and final_path.stat().st_size > 100_000:
        return (job.volume_num, "skipped (already exists)", time.monotonic() - t0, final_path)

    sess = http_session()
    cover_path = extract_or_fetch_cover(job, vm, covers_dir, sess)

    with tempfile.TemporaryDirectory(prefix=f"eidolon_kcc_v{job.volume_num:03d}_") as tmp_root:
        tmp_root_p = Path(tmp_root)
        stage_dir = stage_input_folder(job, series, vm, cover_path, tmp_root_p / "src")
        kcc_out_dir = tmp_root_p / "out"
        kcc_out_dir.mkdir(parents=True, exist_ok=True)

        full_title = (
            f"{series.title}, Vol. {job.volume_num:03d}: {vol_subtitle}"
            if vol_subtitle
            else f"{series.title}, Vol. {job.volume_num:03d}"
        )

        cmd = [
            str(kcc_python),
            str(kcc_script),
            "-p",
            profile,
            "-m",  # Manga right-to-left
            "-u",  # Upscale to exact 1440x1920 Kobo Sage panel
            "-r",
            "0",  # Split double-page spreads cleanly in RTL portrait order
            "-c",
            "2",  # Auto-crop margins + page numbers
            "--autolevel",  # Deep crisp black ink point for Carta 1200
            "--mozjpeg",  # Lossless-optimized crisp grayscale JPEGs
            "--jpeg-quality",
            str(jpeg_quality),
            "-f",
            "EPUB",  # Kobo KEPUB fixed-layout (.kepub.epub)
            "-t",
            full_title,
            "-a",
            series.author,
            "--language",
            "en-US",
            "--filename",
            safe_stem,
            "-o",
            str(kcc_out_dir),
            str(stage_dir),
        ]

        kcc_tmp_dir = tmp_root_p / "kcc_tmp"
        kcc_tmp_dir.mkdir(parents=True, exist_ok=True)
        env = os.environ.copy()
        env["QT_QPA_PLATFORM"] = "offscreen"
        # Isolate TMPDIR per KCC invocation: KCC cleans up `KCC-*` inside TMPDIR on
        # startup, so sharing the global /var/folders TMPDIR across workers deletes
        # sibling workers' active temp workspaces!
        env["TMPDIR"] = str(kcc_tmp_dir)
        env["TEMP"] = str(kcc_tmp_dir)
        env["TMP"] = str(kcc_tmp_dir)
        proc = subprocess.run(cmd, capture_output=True, text=True, env=env)
        if proc.returncode != 0:
            err = (proc.stderr or proc.stdout or "unknown error").strip().splitlines()[-4:]
            return (job.volume_num, f"FAILED (rc={proc.returncode}): {' | '.join(err)}", time.monotonic() - t0, None)

        produced = list(kcc_out_dir.glob("*.kepub.epub")) or list(kcc_out_dir.glob("*.epub"))
        if not produced:
            return (job.volume_num, "FAILED: KCC produced no .kepub.epub output", time.monotonic() - t0, None)

        # Sanity-check output has at least as many images as staged input pages (minus ComicInfo)
        src_img_count = sum(1 for p in stage_dir.iterdir() if p.suffix.lower() in IMAGE_EXTS)
        with zipfile.ZipFile(produced[0], "r") as zchk:
            out_img_count = sum(1 for n in zchk.namelist() if n.startswith("OEBPS/Images/"))
        if out_img_count < max(10, int(src_img_count * 0.8)):
            return (
                job.volume_num,
                f"FAILED: truncated output ({out_img_count} imgs vs {src_img_count} input pages)",
                time.monotonic() - t0,
                None,
            )

        out_series_dir.mkdir(parents=True, exist_ok=True)
        shutil.move(str(produced[0]), str(final_path))
        enrich_kepub_opf(final_path, series, vm, job)

    size_mb = final_path.stat().st_size / (1024 * 1024)
    return (job.volume_num, f"OK ({size_mb:.1f} MB)", time.monotonic() - t0, final_path)


def infer_series_name(input_dir: Path) -> str:
    name = input_dir.name
    # Strip trailing parenthetical tags like "(Digital) (1r0n)"
    name = re.sub(r"\s*\([^)]*\)", "", name)
    name = re.sub(r"\s*\[[^\]]*\]", "", name)
    return name.strip() or "Manga"


def main() -> int:
    ap = argparse.ArgumentParser(
        description="Calibre-free KCC + metadata + cover pipeline for Kobo Sage & Eidolon."
    )
    ap.add_argument("input_dir", type=Path, help="Folder containing raw manga .cbz files")
    ap.add_argument("--series", type=str, default=None, help="Series title (auto-inferred if omitted)")
    ap.add_argument(
        "--out",
        type=Path,
        default=Path.home() / "Documents/manga/Kobo Ready",
        help="Output root directory (series subfolder created inside)",
    )
    ap.add_argument("--profile", default="KoS", help="KCC device profile (default: KoS = Kobo Sage 1440x1920)")
    ap.add_argument("--jpeg-quality", type=int, default=75, help="MozJPEG quality 1-95 (default: 75 — crisp e-ink sweet spot)")
    ap.add_argument("--workers", type=int, default=2, help="Parallel KCC worker processes (default: 2; KCC also parallelizes internally)")
    ap.add_argument("--only", type=str, default=None, help="Comma-separated volume numbers or ranges (e.g. 1,2,112-115)")
    ap.add_argument("--no-bundle", action="store_true", help="Skip bundling loose post-volume chapters")
    ap.add_argument("--refresh-meta", action="store_true", help="Force re-fetching metadata from APIs")
    ap.add_argument("--overwrite", action="store_true", help="Re-convert even if output .kepub.epub already exists")
    ap.add_argument(
        "--kcc-home",
        type=Path,
        default=Path.home() / ".local/share/eidolon-kcc",
        help="Path to isolated KCC venv + source checkout",
    )
    args = ap.parse_args()

    input_dir = args.input_dir.expanduser().resolve()
    if not input_dir.is_dir():
        print(f"Error: input directory not found: {input_dir}", file=sys.stderr)
        return 1

    kcc_python = args.kcc_home / ".venv/bin/python"
    kcc_script = args.kcc_home / "src/kcc-c2e.py"
    if not kcc_python.exists() or not kcc_script.exists():
        print(f"Error: KCC CLI not found at {args.kcc_home}. Run tools/manga-prep/run.sh to bootstrap.", file=sys.stderr)
        return 1

    series_name = args.series or infer_series_name(input_dir)
    out_series_dir = args.out.expanduser().resolve() / sanitize_filename(series_name)
    meta_dir = out_series_dir / ".meta"
    covers_dir = meta_dir / "covers"
    meta_cache = meta_dir / "metadata.json"

    series = fetch_full_metadata(series_name, meta_cache, refresh=args.refresh_meta)
    jobs = discover_jobs(input_dir, series, bundle_chapters=not args.no_bundle)

    if args.only:
        wanted: set[int] = set()
        for part in args.only.split(","):
            part = part.strip()
            if "-" in part:
                a, b = part.split("-", 1)
                wanted.update(range(int(a), int(b) + 1))
            elif part.isdigit():
                wanted.add(int(part))
        jobs = [j for j in jobs if j.volume_num in wanted]

    if not jobs:
        print("No matching manga volumes found to process.")
        return 0

    print(
        f"[manga-prep] Series: {series.title} by {series.author} | "
        f"{len(jobs)} volume(s) -> {out_series_dir} | profile={args.profile} | workers={args.workers}"
    )

    t_all = time.monotonic()
    ok_count = 0
    skip_count = 0
    fail_count = 0

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.workers)) as pool:
        futs = {
            pool.submit(
                convert_single_job,
                job,
                series,
                out_series_dir,
                covers_dir,
                kcc_python,
                kcc_script,
                args.profile,
                args.jpeg_quality,
                args.overwrite,
            ): job
            for job in jobs
        }
        done = 0
        for fut in concurrent.futures.as_completed(futs):
            done += 1
            vnum, status, secs, out_p = fut.result()
            if status.startswith("OK"):
                ok_count += 1
            elif status.startswith("skipped"):
                skip_count += 1
            else:
                fail_count += 1
            label = out_p.name if out_p else f"Vol. {vnum:03d}"
            print(f"[{done:03d}/{len(jobs):03d}] v{vnum:03d} | {status} ({secs:.1f}s) | {label}", flush=True)

    elapsed = time.monotonic() - t_all
    print(
        f"[manga-prep] Finished in {elapsed:.1f}s — converted={ok_count}, skipped={skip_count}, failed={fail_count}"
    )
    return 0 if fail_count == 0 else 2


if __name__ == "__main__":
    raise SystemExit(main())

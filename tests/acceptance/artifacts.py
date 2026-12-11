"""Validate public files and render provenance without importing product code."""
import hashlib
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import sys
from urllib.parse import unquote, urlparse


class ImageReferences(HTMLParser):
    def __init__(self):
        super().__init__()
        self.images = set()

    def handle_starttag(self, tag, attributes):
        attrs = dict(attributes)
        if tag in ("img", "source"):
            if attrs.get("src"):
                self.images.add(attrs["src"])
            for entry in attrs.get("srcset", "").split(","):
                if entry.strip():
                    self.images.add(entry.strip().split()[0])
        if tag == "meta" and attrs.get("property", attrs.get("name", "")) in ("og:image", "twitter:image"):
            if attrs.get("content"):
                self.images.add(attrs["content"])
        if tag == "link" and "icon" in attrs.get("rel", "") and attrs.get("href"):
            self.images.add(attrs["href"])
        if tag == "video" and attrs.get("poster"):
            self.images.add(attrs["poster"])
        if tag == "image":
            value = attrs.get("href", attrs.get("xlink:href"))
            if value:
                self.images.add(value)


def references(text, screenshots_only=False):
    class ScreenshotReferences(ImageReferences):
        def handle_starttag(self, tag, attributes):
            attrs = dict(attributes)
            # Favicon and CSS decoration are not screenshots; exempt only icon links.
            if tag == "link" and "icon" in attrs.get("rel", "").lower().split():
                return
            super().handle_starttag(tag, attributes)

    parser = ScreenshotReferences() if screenshots_only else ImageReferences()
    parser.feed(text)
    result = parser.images
    result.update(re.findall(r"!\[[^\]]*\]\(<?([^\s)>]+)>?(?:\s+[^)]*)?\)", text))
    definitions = dict(re.findall(r"(?m)^\s*\[([^]]+)\]:\s*<?([^\s>]+)>?", text))
    for label, explicit in re.findall(r"!\[([^]]*)\]\[([^]]*)\]", text):
        key = explicit or label
        assert key in definitions, "undefined image reference " + key
        result.add(definitions[key])
    for match in re.finditer(r"url\(\s*(?:\"([^\"]*)\"|'([^']*)'|([^)'\"\s]+))", text):
        ref = next(value for value in match.groups() if value is not None)
        # Favicon and CSS decoration are not screenshots; only these CSS URLs are exempt.
        if screenshots_only and (ref.startswith("#") or re.match(r"data:image/svg\+xml[;,]", ref, re.I)):
            continue
        result.add(ref)
    return result


def digest(path):
    assert path.is_file(), "image not built: " + str(path)
    data = path.read_bytes()
    assert data, "empty image: " + str(path)
    return hashlib.sha256(data).hexdigest()


def images(repo, *manifests):
    repo = Path(repo).resolve()
    rendered = set()
    for name in manifests:
        manifest_path = Path(name)
        manifest = json.loads(manifest_path.read_text())
        rows = manifest.get("renders")
        assert isinstance(rows, list) and rows, "empty render manifest: " + name
        for row in rows:
            assert row.get("screen"), "render entry has no built screen"
            source = (manifest_path.parent / row["file"]).resolve()
            assert source.is_relative_to(manifest_path.parent.resolve()), "render escapes manifest directory"
            rendered.add(digest(source))
    for document in ("README.md", "index.html"):
        text = (repo / document).read_text()
        if document == "README.md":
            # Generated More apps grid, owner decision 2026-12-10.
            # Prefer the generator's closing marker; never cross the next section.
            text = re.sub(r"(?ms)^## More apps[ \t]*\n.*?(?=^<!-- registry:apps:end -->|^## |\Z)", "", text)
        elif document == "index.html":
            # Registry icons in More apps, owner decision 2026-12-11.
            # Never cross another section boundary.
            text = re.sub(r"""(?is)<section\b[^>]*\sid=["']more-apps["'][^>]*>(?:(?!</?section\b).)*</section\s*>""", "", text)
        refs = references(text, screenshots_only=document == "index.html")
        assert refs, document + " references no images"
        for ref in sorted(refs):
            url = urlparse(ref)
            assert url.scheme != "data", "inline image has no manifest provenance: " + ref[:80]
            assert not url.netloc or url.netloc in ("getrun.dev", "www.getrun.dev"), "external image is not in a local render manifest: " + ref
            image = (repo / unquote(url.path).lstrip("/")).resolve()
            assert image.is_relative_to(repo), "image escapes repository: " + ref
            assert digest(image) in rendered, "image bytes do not match any manifest-listed render: " + ref


def registry(directory):
    root = Path(directory)
    entries = []
    def visit(value):
        if isinstance(value, dict):
            if value.get("kind") == "menu-bar":
                entries.append(value)
            for child in value.values():
                visit(child)
        elif isinstance(value, list):
            for child in value:
                visit(child)
    for parent, directories, files in os.walk(root):
        directories[:] = [d for d in directories if d not in (".git", "node_modules", ".build", ".venv")]
        for file in files:
            if file.endswith(".json"):
                visit(json.loads((Path(parent) / file).read_text()))
    matches = []
    for entry in entries:
        text = json.dumps(entry)
        if "ro.danieltamas.rundev" in text:
            matches.append(entry)
            assert isinstance(entry.get("mac"), dict), "Run.dev entry missing mac metadata"
            assert "RunDevSource" in text, "Run.dev entry missing RunDevSource"
            assert "brew install --cask danieltamas/tap/rundev" in text
            assert "icons/rundev-2.png" in text
    assert len(matches) == 1, "registry must contain exactly one Run.dev menu-bar entry"
    assert (root / "icons/rundev-2.png").is_file(), "registry icon not built"


if __name__ == "__main__":
    operation, *arguments = sys.argv[1:]
    if operation == "images":
        images(*arguments)
    elif operation == "registry":
        registry(*arguments)
    else:
        raise AssertionError("unknown artifact check: " + operation)

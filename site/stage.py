"""Stage strata's docs as a Zola site, in a build directory only.

    python3 site/stage.py --repo . --out build --rev 1a2b3c4

Copies site/ (config, templates, static) to --out and writes content/ from
README.md, docs/*.md and site/features/*.md, as site/pages.toml lists them:

- docs/*.md become the Documentation section (content/documentation/), the
  source of truth for every detail; each keeps its old URL (/usage/ and so
  on) as a redirect;
- site/features/*.md become the Features section (content/features/):
  short, hand-written pages that show one feature and link into the docs;
- each page gets front matter (title, order, its source file, and a docs
  page's sidebar group or a feature's summary, keys, card figure and
  whether macOS has it, which must agree with its "On macOS" section); its
  own `# Title` line is dropped, as the template prints the title;
- every heading gets an explicit id, slugged as GitHub does, so the anchors
  the docs already link to (written for GitHub) work on the site too;
- links between pages, written as relative links that work on GitHub
  (`../../docs/usage.md#projects` from a feature), become Zola's checked
  `@/documentation/usage.md#projects` links, and links to anything else in
  the repo go to it on GitHub at this commit;
- illustrations are placed after the first paragraph of their heading;
- the landing page takes the README's two opening paragraphs;
- the logo SVGs in assets/ are copied into static/ (favicon, top bar).

Nothing is written into the repository. Any link to a page or anchor that
does not exist, a figure whose heading is missing, or a relative link to a
file outside the repo fails the build, so a renamed heading is caught here.
"""

import argparse
import posixpath
import re
import shutil
import sys
import tomllib
from pathlib import Path

LINK = re.compile(r"(\]\()([^)\s]+)(\))")
# A code span ends at as many backticks as it began with.
CODE_OR_LINK = re.compile(r"(?P<code>(?<!`)(?P<ticks>`+)(?!`).*?(?<!`)(?P=ticks)(?!`))|(?P<open>\]\()(?P<target>[^)\s]+)\)")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*$")
FENCE = re.compile(r"^\s*(```|~~~)")


class StageError(Exception):
    pass


def github_slug(text):
    """A heading's anchor as GitHub writes it (github-slugger): the rendered
    text, lowercased, without punctuation, spaces as hyphens."""
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)  # links: their text
    text = text.replace("`", "").replace("*", "")
    text = text.lower()
    text = re.sub(r"[^\w\- ]", "", text)
    return text.replace(" ", "-")


def outside_fences(lines):
    """Yield (index, line) for the lines that are not inside a code fence."""
    fenced = False
    for i, line in enumerate(lines):
        if FENCE.match(line):
            fenced = not fenced
            continue
        if not fenced:
            yield i, line


def headings(lines):
    """(index, level, text, slug) for each heading, with GitHub's -1, -2
    suffixes on repeated slugs."""
    seen = {}
    found = []
    for i, line in outside_fences(lines):
        m = HEADING.match(line)
        if not m:
            continue
        base = github_slug(m.group(2))
        n = seen.get(base, 0)
        seen[base] = n + 1
        found.append((i, len(m.group(1)), m.group(2), base if n == 0 else f"{base}-{n}"))
    return found


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def illustration(site, name):
    """An illustration's HTML as one markdown HTML block."""
    path = site / "templates" / "illustrations" / f"{name}.html"
    if not path.is_file():
        raise StageError(f"figure {name!r}: no {path}")
    # A markdown HTML block ends at a blank line, and an indented line after
    # one would become code: the figure must be one block with no blank line.
    return "\n".join(l.strip() for l in path.read_text().splitlines() if l.strip())


def figure_html(site, figure):
    body = illustration(site, figure["name"])
    return (
        f'<figure class="fig" id="fig-{figure["name"]}">'
        f'<div class="stage ill">{body}<span class="ill-tag">Illustration</span></div>'
        f'<figcaption><span class="lbl">Illustration</span>'
        f'<span>{figure["caption"]} Drawn from strata\'s design tokens; not a screenshot.</span>'
        f"</figcaption></figure>"
    )


def place_figures(lines, figures, site, source):
    """Insert each figure after the first paragraph under its heading."""
    found = {text: i for i, _, text, _ in headings(lines)}
    # From the bottom up, so earlier indices stay valid.
    placed = []
    for figure in figures:
        if figure["after"] not in found:
            raise StageError(f"{source}: figure {figure['name']!r}: no heading {figure['after']!r}")
        i = found[figure["after"]] + 1
        while i < len(lines) and not lines[i].strip():
            i += 1
        while i < len(lines) and lines[i].strip():
            i += 1
        # A paragraph ending in a colon introduces what follows: keep them
        # together, and place the figure after that block instead.
        if lines[i - 1].rstrip().endswith(":"):
            while i < len(lines) and not lines[i].strip():
                i += 1
            while i < len(lines) and lines[i].strip():
                i += 1
        placed.append((i, figure))
    for i, figure in sorted(placed, key=lambda p: p[0], reverse=True):
        lines[i:i] = ["", figure_html(site, figure), ""]
    return lines


def rewrite_link(target, source, anchors, sections, repo, rev):
    """A link as the site should write it, or a StageError. `source` and the
    keys of `anchors` and `sections` are paths in the repo
    (docs/usage.md); `sections` maps each to its page under content/."""
    if re.match(r"^[a-z]+:", target):  # http:, https:, mailto:
        return target
    path, _, anchor = target.partition("#")
    if not path:
        if anchor not in anchors[source]:
            raise StageError(f"{source}: no heading for #{anchor}")
        return target
    resolved = posixpath.normpath(posixpath.join(posixpath.dirname(source), path))
    if resolved in sections:
        if anchor and anchor not in anchors[resolved]:
            raise StageError(f"{source}: link to {resolved}#{anchor}, which has no such heading")
        return f"@/{sections[resolved]}" + (f"#{anchor}" if anchor else "")
    if resolved.startswith("..") or not (repo / resolved).exists():
        raise StageError(f"{source}: link to {target}, which is not in the repository")
    kind = "tree" if (repo / resolved).is_dir() else "blob"
    # A build from a dirty tree links to the commit it started from.
    rev = rev.removesuffix("-dirty")
    return f"https://github.com/calebstewart/strata/{kind}/{rev}/{resolved}" + (f"#{anchor}" if anchor else "")


def stage_page(source, page, front, text, anchors, sections, site, repo, rev):
    """A page's content file: `front` (TOML lines after the title) as front
    matter, then its text with ids on headings, figures and links."""
    lines = place_figures(text.splitlines(), page.get("figure", []), site, source)
    heads = {i: (level, slug) for i, level, _, slug in headings(lines)}
    out = []
    dropped_title = False
    fenced = False
    for i, line in enumerate(lines):
        if FENCE.match(line):
            fenced = not fenced
        elif not fenced and i in heads:
            level, slug = heads[i]
            if level == 1 and not dropped_title:
                dropped_title = True
                continue
            line = f"{line.rstrip()} {{#{slug}}}"
        elif not fenced:
            # Not inside inline code: `[x](y)` there is text, not a link.
            line = CODE_OR_LINK.sub(
                lambda m: m.group(0)
                if m.group("code")
                else m.group("open") + rewrite_link(m.group("target"), source, anchors, sections, repo, rev) + ")",
                line,
            )
        out.append(line)
    front = "\n".join(["+++", f"title = {toml_str(page['title'])}", *front, "+++"])
    return front + "\n" + "\n".join(out).strip("\n") + "\n"


def readme_intro(readme):
    """The README's paragraphs between its title and the first heading,
    list or blockquote: what strata is, for the landing page. Anything above
    the title (the logo) is skipped."""
    title = re.search(r"^# .*$", readme, re.MULTILINE)
    if not title:
        raise StageError("README.md: no # title")
    paras = []
    for block in readme[title.end() :].strip().split("\n\n"):
        block = block.strip()
        if not block or block.startswith(("#", ">", "- ", "* ", "|")):
            break
        paras.append(block)
    if not paras:
        raise StageError("README.md: no introduction under the title")
    return "\n\n".join(paras)


def stage(repo, out, rev):
    site = repo / "site"
    toml = tomllib.loads((site / "pages.toml").read_text())
    docs, features = toml["page"], toml["feature"]
    groups = tomllib.loads((site / "config.toml").read_text())["extra"]["groups"]

    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.copytree(site / "templates", out / "templates")
    shutil.copytree(site / "static", out / "static")
    logos = sorted((repo / "assets").glob("strata*.svg"))
    if not logos:
        raise StageError("assets/: no strata*.svg logo to copy")
    for svg in logos:
        shutil.copy(svg, out / "static" / svg.name)
    config = (site / "config.toml").read_text()
    (out / "config.toml").write_text(config.replace("@REV@", rev))

    # Every page by its path in the repo, and where it goes under content/.
    sections = {}
    for page in docs:
        if page["group"] not in groups:
            raise StageError(f"{page['source']}: group {page['group']!r} is not in config.toml's extra.groups")
        sections[f"docs/{page['source']}"] = f"documentation/{page['source']}"
    for page in features:
        sections[f"site/features/{page['source']}"] = f"features/{page['source']}"
    texts = {}
    for source in sections:
        path = repo / source
        if not path.is_file():
            raise StageError(f"site/pages.toml lists {source}, which is not in the repository")
        texts[source] = path.read_text()
    anchors = {name: {slug for *_, slug in headings(text.splitlines())} for name, text in texts.items()}

    def write(source, page, front):
        staged = stage_page(source, page, front, texts[source], anchors, sections, site, repo, rev)
        dest = out / "content" / sections[source]
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(staged)

    for weight, page in enumerate(docs, start=1):
        slug = page["source"].removesuffix(".md")
        write(
            f"docs/{page['source']}",
            page,
            [
                f"weight = {weight}",
                # The URL each doc had before the Documentation section.
                f"aliases = [{toml_str(f'/{slug}/')}]",
                "[extra]",
                f"group = {toml_str(page['group'])}",
                f"description = {toml_str(page['description'])}",
                f"source = {toml_str('docs/' + page['source'])}",
            ],
        )
    for weight, page in enumerate(features, start=1):
        if page.get("macos") not in ("yes", "partly", "no"):
            raise StageError(f"site/features/{page['source']}: `macos` must be yes, partly or no")
        has_section = "on-macos" in anchors[f"site/features/{page['source']}"]
        if has_section != (page["macos"] != "no"):
            raise StageError(
                f"site/features/{page['source']}: `macos` is {page['macos']}, "
                f"but there is {'an' if has_section else 'no'} \"On macOS\" section"
            )
        if not page.get("figure"):
            raise StageError(f"site/features/{page['source']}: a feature needs a figure, its first is its card's")
        write(
            f"site/features/{page['source']}",
            page,
            [
                f"weight = {weight}",
                f"description = {toml_str(page['summary'])}",
                "[extra]",
                f"key = {toml_str(page.get('key', ''))}",
                f"macos = {toml_str(page['macos'])}",
                f"macos_key = {toml_str(page.get('macos_key', ''))}",
                # Another key on macOS, or none there: each is shown with its system.
                f"split_keys = {'true' if 'macos_key' in page else 'false'}",
                f"figure = {toml_str(illustration(site, page['figure'][0]['name']))}",
                f"source = {toml_str('site/features/' + page['source'])}",
            ],
        )

    content = out / "content"
    (content / "documentation" / "_index.md").write_text(
        "+++\n" 'title = "Documentation"\n' 'sort_by = "weight"\n' 'template = "documentation.html"\n' "+++\n"
    )
    index = "site/features/_index.md"
    anchors[index] = set()  # it has no headings of its own
    (content / "features" / "_index.md").write_text(
        "+++\n"
        'title = "Features"\n'
        'sort_by = "weight"\n'
        'template = "features.html"\n'
        'page_template = "feature.html"\n'
        "+++\n" + LINK.sub(
            lambda m: m.group(1) + rewrite_link(m.group(2), index, anchors, sections, repo, rev) + m.group(3),
            (repo / index).read_text(),
        )
    )
    intro = readme_intro((repo / "README.md").read_text())
    (content / "_index.md").write_text(
        "+++\n" 'title = "strata"\n' 'template = "index.html"\n' "+++\n" + intro + "\n"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--repo", type=Path, required=True, help="the checkout (with README.md, docs/, site/ and assets/)")
    parser.add_argument("--out", type=Path, required=True, help="the build directory to write (replaced)")
    parser.add_argument("--rev", default="main", help="the commit, for GitHub links and the footer")
    args = parser.parse_args()
    try:
        stage(args.repo.resolve(), args.out, args.rev)
    except StageError as e:
        sys.exit(f"stage: {e}")


if __name__ == "__main__":
    main()

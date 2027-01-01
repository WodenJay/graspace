"""Import vscode-icons 13.0.0 from the upstream release VSIX (see notice)."""
import json
import sys
import zipfile
from pathlib import Path

root = Path(__file__).parent
archive = zipfile.ZipFile(sys.argv[1])
theme = json.loads(archive.read("extension/dist/src/vsicons-icon-theme.json"))
# The companion manifest resolves language IDs to concrete filenames and suffixes.
resolved = json.loads(archive.read("extension/dist/src/vsicons-icon-theme-zed.json"))["themes"][0]

# Microsoft, Adobe, Apple and GitHub artwork requiring permission. Keep the match
# (e.g. for an exact filename) but point it to the generic icon.
omit = set("""
access al al_dal asp aspx azure azurepipelines azureresourcemanager azurestreamanalytics
bicep c_al copilot csproj devcontainer excel fsproj infopath kusto lync minecraft
mlang njsproj nuget onenote outlook powerbi powerpoint powershell powershell_format
powershell_psd powershell_psm powershell_types publisher razor sln sqlproj tfs
vb vbhtml vbproj vcxproj vs vscode vscode_test vsix vsixmanifest windows word xaml
ai fla flash pdf photoshop xfl applescript ios macos xcode github
""".split())

assets = set()


def icon(key, default):
    product = key.removeprefix("_fd_").removeprefix("_f_").removeprefix("light_").removesuffix("_open")
    path = theme["iconDefinitions"][key]["iconPath"]
    if not path or product in omit:
        path = theme["iconDefinitions"][theme[default]]["iconPath"]
    name = Path(path).name
    assets.add(name)
    return name


def mapping(kind, default, extra=None):
    dark = theme[kind]
    light = theme["light"][kind]
    variants = {value: theme["light"]["languageIds"][key] for key, value in theme["languageIds"].items()}
    result = {}
    for name, key in (extra or {}).items():
        if kind == "fileExtensions" and name in theme["languageIds"]:
            key = theme["languageIds"][name]
        result[name.lower()] = [icon(key, default), icon(variants.get(key, key), default)]
    for name, key in dark.items():
        result[name.lower()] = [icon(key, default), icon(light[name], default)]
    if kind != "fileExtensions":
        result[""] = [icon(t[default], default) for t in (theme, theme["light"])]
    return dict(sorted(result.items()))


index = {
    "files": mapping("fileNames", "file", resolved["file_stems"]),
    "suffixes": mapping("fileExtensions", "file", resolved["file_suffixes"]),
    "folders": mapping("folderNames", "folder"),
    "expanded": mapping("folderNamesExpanded", "folderExpanded"),
}
(root / "index.json").write_text(json.dumps(index, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
directory = root / "svg"
directory.mkdir(exist_ok=True)
for old in directory.glob("*.svg"):
    if old.name not in assets:
        old.unlink()
for name in sorted(assets):
    (directory / name).write_bytes(archive.read("extension/icons/" + name))

# SPDX-License-Identifier: Apache-2.0
"""End-to-end: sign, publish to canary, promote to stable, and let a real apt-get verify the signatures.
Written before implementation (TDD). Needs gpg, reprepro, dpkg-deb and apt-get."""
import os
import shutil
import subprocess
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[1]
pytestmark = pytest.mark.skipif(
    not all(shutil.which(t) for t in ["gpg", "reprepro", "dpkg-deb", "apt-get"]),
    reason="needs gpg, reprepro, dpkg-deb and apt-get",
)


def run(args, env=None, cwd=None, check=True):
    return subprocess.run(args, env=env, cwd=cwd, check=check, capture_output=True, text=True)


@pytest.fixture()
def signing(tmp_path):
    gnupg = tmp_path / "gnupg"
    gnupg.mkdir(mode=0o700)
    params = tmp_path / "params"
    params.write_text(
        "%no-protection\nKey-Type: eddsa\nKey-Curve: ed25519\nKey-Usage: sign\n"
        "Name-Real: AetherOS Test Repo\nName-Email: repo-test@aetheros.example\nExpire-Date: 0\n%commit\n"
    )
    env = {**os.environ, "GNUPGHOME": str(gnupg)}
    run(["gpg", "--batch", "--gen-key", str(params)], env=env)
    fpr = run(["gpg", "--batch", "--with-colons", "--list-secret-keys"], env=env).stdout
    key_id = next(line.split(":")[9] for line in fpr.splitlines() if line.startswith("fpr:"))
    return {"gnupg": str(gnupg), "key_id": key_id, "env": env}


def make_deb(dest: Path, version: str) -> Path:
    stage = dest / f"stage-{version}"
    (stage / "DEBIAN").mkdir(parents=True)
    (stage / "usr/share/doc/aetheros-test").mkdir(parents=True)
    (stage / "usr/share/doc/aetheros-test/README").write_text(f"version {version}\n")
    (stage / "DEBIAN/control").write_text(
        f"Package: aetheros-test\nVersion: {version}\nSection: misc\nPriority: optional\nArchitecture: all\nMaintainer: Test <t@example.invalid>\nDescription: test package\n"
    )
    out = dest / f"aetheros-test_{version}_all.deb"
    run(["dpkg-deb", "--root-owner-group", "--build", str(stage), str(out)])
    return out


def test_setup_publish_promote_and_apt_verifies_the_signature(signing, tmp_path):
    repo_dir = tmp_path / "repo"
    env = {**signing["env"], "AETHER_REPO_SIGNING_KEY": signing["key_id"]}
    run(["bash", str(REPO / "setup-repo.sh"), str(repo_dir)], env=env)
    assert (repo_dir / "public/aetheros-archive-keyring.gpg").is_file()

    deb = make_deb(tmp_path, "1.0")
    run(["bash", str(REPO / "publish.sh"), str(repo_dir), "canary", str(deb)], env=env)
    run(["bash", str(REPO / "promote.sh"), str(repo_dir), "aetheros-test", "1.0", "canary", "stable"], env=env)

    stable_release = repo_dir / "dists/stable/Release"
    assert stable_release.is_file()
    run(["gpg", "--batch", "--verify", str(repo_dir / "dists/stable/Release.gpg"), str(stable_release)], env=env)
    packages = (repo_dir / "dists/stable/main/binary-amd64/Packages").read_text()
    assert "Package: aetheros-test" in packages and "Version: 1.0" in packages

    # A real apt client accepts the signed repository when it trusts the published key...
    apt_root = tmp_path / "apt"
    for d in ["lists/partial", "cache/archives/partial"]:
        (apt_root / d).mkdir(parents=True)
    keyring = repo_dir / "public/aetheros-archive-keyring.gpg"
    sources = apt_root / "aetheros.sources"
    sources.write_text(f"Types: deb\nURIs: file://{repo_dir}\nSuites: stable\nComponents: main\nSigned-By: {keyring}\n")
    apt_opts = [
        "-o", f"Dir::State::Lists={apt_root / 'lists'}",
        "-o", f"Dir::Cache={apt_root / 'cache'}",
        "-o", "Dir::Etc::sourcelist=/dev/null",
        "-o", f"Dir::Etc::sourceparts={apt_root}",
        "-o", "Debug::NoLocking=1",
        "-o", "APT::Get::List-Cleanup=0",
    ]
    ok = run(["apt-get", *apt_opts, "update"], check=False)
    assert ok.returncode == 0, ok.stderr

    # ...and refuses it when the trusted key is a different one (key pinning works).
    other_dir = tmp_path / "other-gnupg"
    other_dir.mkdir(mode=0o700)
    other_env = {**os.environ, "GNUPGHOME": str(other_dir)}
    params = tmp_path / "params2"
    params.write_text("%no-protection\nKey-Type: eddsa\nKey-Curve: ed25519\nKey-Usage: sign\nName-Real: Impostor\nName-Email: x@example.invalid\nExpire-Date: 0\n%commit\n")
    run(["gpg", "--batch", "--gen-key", str(params)], env=other_env)
    impostor = run(["gpg", "--batch", "--export", "--armor"], env=other_env).stdout
    impostor_key = apt_root / "impostor.gpg"
    impostor_key.write_bytes(subprocess.run(["gpg", "--dearmor"], input=impostor.encode(), capture_output=True, check=True).stdout)
    # apt can exit 0 while a source fails, so judge by apt's own signature error and by
    # what was downloaded: no package index may be stored for the untrusted source.
    bad_root = tmp_path / "apt-bad"
    for d in ["lists/partial", "cache/archives/partial"]:
        (bad_root / d).mkdir(parents=True)
    bad_opts = [
        "-o", f"Dir::State::Lists={bad_root / 'lists'}",
        "-o", f"Dir::Cache={bad_root / 'cache'}",
        "-o", "Dir::Etc::sourcelist=/dev/null",
        "-o", f"Dir::Etc::sourceparts={bad_root}",
        "-o", "Debug::NoLocking=1",
    ]
    (bad_root / "aetheros.sources").write_text(f"Types: deb\nURIs: file://{repo_dir}\nSuites: stable\nComponents: main\nSigned-By: {impostor_key}\n")
    bad = run(["apt-get", *bad_opts, "update"], check=False)
    combined = bad.stdout + bad.stderr
    assert "NO_PUBKEY" in combined or "couldn't be verified" in combined, combined
    stored = [p.name for p in (bad_root / "lists").iterdir() if "Packages" in p.name or "Release" in p.name]
    assert stored == [], f"apt stored index files from an untrusted source: {stored}"


def test_promote_refuses_a_version_the_source_does_not_have(signing, tmp_path):
    repo_dir = tmp_path / "repo"
    env = {**signing["env"], "AETHER_REPO_SIGNING_KEY": signing["key_id"]}
    run(["bash", str(REPO / "setup-repo.sh"), str(repo_dir)], env=env)
    deb = make_deb(tmp_path, "1.0")
    run(["bash", str(REPO / "publish.sh"), str(repo_dir), "canary", str(deb)], env=env)
    result = run(["bash", str(REPO / "promote.sh"), str(repo_dir), "aetheros-test", "9.9", "canary", "stable"], env=env, check=False)
    assert result.returncode != 0
    assert "not in canary" in result.stderr


def test_publish_only_accepts_canary_and_refuses_direct_stable(signing, tmp_path):
    repo_dir = tmp_path / "repo"
    env = {**signing["env"], "AETHER_REPO_SIGNING_KEY": signing["key_id"]}
    run(["bash", str(REPO / "setup-repo.sh"), str(repo_dir)], env=env)
    deb = make_deb(tmp_path, "1.0")
    result = run(["bash", str(REPO / "publish.sh"), str(repo_dir), "stable", str(deb)], env=env, check=False)
    assert result.returncode != 0
    assert "only canary accepts uploads" in result.stderr


def test_setup_refuses_without_a_signing_key(signing, tmp_path):
    env = {k: v for k, v in signing["env"].items() if k != "AETHER_REPO_SIGNING_KEY"}
    result = run(["bash", str(REPO / "setup-repo.sh"), str(tmp_path / "repo")], env=env, check=False)
    assert result.returncode != 0
    assert "AETHER_REPO_SIGNING_KEY" in result.stderr

import assert from "node:assert/strict";
import test from "node:test";
import { detectDownloadPlatform } from "../app/data/downloadPlatform.ts";
import { FALLBACK_RELEASE, RELEASES_URL } from "../app/data/portus.ts";
import { buildRelease, getDownloadMirrors, resolveRelease } from "../app/data/releaseAssets.ts";

const tag = "v0.3.1";
const armUrl = `${RELEASES_URL}/download/${tag}/Portus-${tag}-macos-arm64.dmg`;
const outdatedUrl = `${RELEASES_URL}/download/v0.2.2/Portus-v0.2.2-windows-x86_64.zip`;
const hash = "a".repeat(64);

test("partial release metadata never borrows an older installer, size, or hash", () => {
  const release = buildRelease(tag, [
    { url: armUrl, size: 0, sha256: "invalid" },
    { url: outdatedUrl, size: 100000, sha256: hash },
  ], null);
  assert.equal(release.tag, tag);
  assert.equal(release.releaseUrl, `${RELEASES_URL}/tag/${tag}`);
  assert.deepEqual(release.assets.map((asset) => asset.id), ["macos-arm64"]);
  assert.equal(release.assets[0].url, armUrl);
  assert.equal(release.assets[0].sizeLabel, "");
  assert.equal(release.assets[0].sha256, null);
  assert.deepEqual(buildRelease(tag, [], null).assets, []);
});

test("provides explicit mirror links only for official installer paths on the current tag", () => {
  const release = buildRelease(tag, [{ url: armUrl, size: 1048576, sha256: `SHA256:${hash.toUpperCase()}` }], null);
  assert.equal(release.assets[0].url, armUrl);
  assert.equal(release.assets[0].sha256, hash);
  assert.equal(release.assets[0].sizeLabel, "1.00 MiB");
  assert.deepEqual(getDownloadMirrors(release.assets[0], tag), [
    { host: "ghfast.top", url: `https://ghfast.top/${armUrl}` },
    { host: "gh-proxy.com", url: `https://gh-proxy.com/${armUrl}` },
  ]);
  assert.deepEqual(getDownloadMirrors({ url: outdatedUrl, sha256: hash }, tag), []);
  assert.deepEqual(getDownloadMirrors({ url: armUrl.replace("github.com", "other.example"), sha256: hash }, tag), []);
  assert.deepEqual(getDownloadMirrors({ url: armUrl, sha256: null }, tag), []);
});

test("an empty manifest falls back to matching or newer GitHub API assets only", async () => {
  const manifest = buildRelease(tag, [], null);
  const api = buildRelease(tag, [{ url: armUrl, size: 1, sha256: hash }], null);
  assert.deepEqual(await resolveRelease(async () => manifest, async () => api, FALLBACK_RELEASE), api);
  const newer = { ...api, tag: "v0.3.2" };
  assert.deepEqual(await resolveRelease(async () => manifest, async () => newer, FALLBACK_RELEASE), newer);
  assert.deepEqual(await resolveRelease(async () => manifest, async () => FALLBACK_RELEASE, FALLBACK_RELEASE), manifest);
});

test("mirror metadata can announce a newer tag but cannot replace verified fallback downloads", async () => {
  const release = await resolveRelease(
    async () => null,
    async () => null,
    FALLBACK_RELEASE,
    async () => ["v0.2.99", FALLBACK_RELEASE.tag, "v0.3.2", "unknown", "v0.3.10"],
  );
  assert.deepEqual(release, { ...FALLBACK_RELEASE, unverifiedTag: "v0.3.10" });
  assert.equal(await resolveRelease(async () => null, async () => null, FALLBACK_RELEASE, async () => ["v0.2.2", FALLBACK_RELEASE.tag]), FALLBACK_RELEASE);
});

test("official metadata for the bundled tag keeps known checksums", async () => {
  const asset = FALLBACK_RELEASE.assets[0];
  const api = buildRelease(FALLBACK_RELEASE.tag, [{ url: asset.url, size: 1 }], null);
  const release = await resolveRelease(async () => null, async () => api, FALLBACK_RELEASE);
  assert.equal(release.assets[0].sha256, asset.sha256);
  assert.equal(release.assets.length, 1);
});

const mac = { platform: "MacIntel", userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", maxTouchPoints: 0 };
const hints = (architecture: string, bitness = "64") => ({
  async getHighEntropyValues() { return { architecture, bitness }; },
});

test("recommends a Mac installer only when the architecture is known", async () => {
  assert.equal(await detectDownloadPlatform(mac), null);
  assert.equal(await detectDownloadPlatform({ ...mac, userAgentData: hints("arm") }), "macos-arm64");
  assert.equal(await detectDownloadPlatform({ ...mac, userAgentData: hints("x86") }), "macos-x86_64");
  assert.equal(await detectDownloadPlatform({ ...mac, maxTouchPoints: 5, userAgentData: hints("arm") }), null);
});

test("does not recommend incompatible desktop packages on mobile, ARM Linux/Windows, or 32-bit Windows", async () => {
  const linux = { platform: "Linux x86_64", userAgent: "Mozilla/5.0 (X11; Linux x86_64)", maxTouchPoints: 0 };
  const win = { platform: "Win32", userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)", maxTouchPoints: 0 };
  assert.equal(await detectDownloadPlatform({ ...linux, userAgent: "Linux; Android 16" }), null);
  assert.equal(await detectDownloadPlatform({ ...linux, userAgentData: hints("arm") }), null);
  assert.equal(await detectDownloadPlatform({ ...win, userAgentData: hints("arm") }), null);
  assert.equal(await detectDownloadPlatform({ ...win, userAgentData: hints("x86", "32") }), null);
  assert.equal(await detectDownloadPlatform({ ...linux, userAgentData: hints("x86") }), "linux-x86_64");
  assert.equal(await detectDownloadPlatform({ ...win, userAgentData: hints("x86") }), "windows-x86_64");
});

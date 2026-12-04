import { FALLBACK_RELEASE, RELEASES_URL } from "./portus.ts";
import type { LatestReleaseData, PlatformId } from "./portus.ts";

interface DownloadMetadata {
  url: string;
  size: number;
  sha256?: string | null;
}

const PLATFORM_SUFFIXES: Record<PlatformId, string> = {
  "macos-arm64": "-macos-arm64.dmg",
  "macos-x86_64": "-macos-x86_64.dmg",
  "windows-x86_64": "-windows-x86_64.zip",
  "linux-x86_64": "-linux-x86_64.tar.gz",
};

const OFFICIAL_RELEASES = new URL(RELEASES_URL);
export const MIRROR_HOSTS = ["ghfast.top", "gh-proxy.com"] as const;

// Release CI publishes only stable vMAJOR.MINOR.PATCH tags.
function releaseVersion(tag: string): string[] | null {
  return /^v?(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/i.exec(tag)?.slice(1) ?? null;
}

function compareTags(a: string, b: string): number {
  const [left, right] = [releaseVersion(a), releaseVersion(b)];
  if (!left || !right) return left ? 1 : right ? -1 : 0;
  for (let i = 0; i < 3; i++) {
    if (left[i] !== right[i]) {
      return left[i].length - right[i].length || (left[i] > right[i] ? 1 : -1);
    }
  }
  return 0;
}

function restoreBundledChecksums(release: LatestReleaseData, bundled: LatestReleaseData): LatestReleaseData {
  if (release.tag !== bundled.tag) return release;
  return {
    ...release,
    assets: release.assets.map((asset) => {
      const known = bundled.assets.find((item) => item.id === asset.id && item.fileName === asset.fileName);
      return asset.sha256 || !known ? asset : { ...asset, sha256: known.sha256 };
    }),
  };
}

export async function resolveRelease(
  getManifest: () => Promise<LatestReleaseData | null>,
  getGitHub: () => Promise<LatestReleaseData | null>,
  bundled: LatestReleaseData,
  getMirrorTags?: () => Promise<string[]>,
): Promise<LatestReleaseData> {
  const manifest = await getManifest().catch(() => null);
  const currentManifest = manifest && compareTags(manifest.tag, bundled.tag) >= 0 ? manifest : null;
  if (currentManifest?.assets.length) return restoreBundledChecksums(currentManifest, bundled);

  const api = await getGitHub().catch(() => null);
  const minTag = currentManifest?.tag ?? bundled.tag;
  const currentApi = api && compareTags(api.tag, minTag) >= 0 ? api : null;
  if (currentApi?.assets.length) return restoreBundledChecksums(currentApi, bundled);

  // Show the confirmed newer tag without mixing in bundled assets from an older tag.
  const confirmed = currentApi ?? currentManifest;
  const release = confirmed && compareTags(confirmed.tag, bundled.tag) > 0 ? confirmed : bundled;
  const hints = await getMirrorTags?.().catch(() => []);
  const newerTag = hints?.reduce((best, tag) => compareTags(tag, best) > 0 ? tag : best, release.tag);
  return newerTag && newerTag !== release.tag ? { ...release, unverifiedTag: newerTag } : release;
}

function officialFileName(rawUrl: string, tag: string): string | undefined {
  let url: URL;
  try {
    url = new URL(rawUrl);
  } catch {
    return undefined;
  }
  if (url.origin !== OFFICIAL_RELEASES.origin || url.username || url.password) {
    return undefined;
  }
  const prefix = `${OFFICIAL_RELEASES.pathname}/download/`;
  if (!url.pathname.toLowerCase().startsWith(prefix.toLowerCase())) return undefined;

  const [assetTag, fileName, ...rest] = url.pathname.slice(prefix.length).split("/");
  if (assetTag !== encodeURIComponent(tag) || rest.length > 0) return undefined;
  return fileName;
}

function normalizeSha256(digest?: string | null): string | null {
  const hash = digest?.trim().replace(/^sha256:/i, "");
  return hash && /^[a-f0-9]{64}$/i.test(hash) ? hash.toLowerCase() : null;
}

export function buildRelease(
  tag: string,
  downloads: DownloadMetadata[],
  publishedAt: string | null,
): LatestReleaseData {
  const files = downloads.flatMap((download) => {
    const fileName = officialFileName(download.url, tag);
    return fileName ? [{ ...download, fileName }] : [];
  });
  const assets = FALLBACK_RELEASE.assets.flatMap((template) => {
    const match = files.find(({ fileName }) => fileName.endsWith(PLATFORM_SUFFIXES[template.id]));
    if (!match) return [];

    return [{
      ...template,
      fileName: match.fileName,
      sizeLabel: Number.isFinite(match.size) && match.size > 0
        ? `${(match.size / (1024 * 1024)).toFixed(2)} MiB`
        : "",
      url: match.url,
      sha256: normalizeSha256(match.sha256),
    }];
  });

  return {
    version: tag.replace(/^v/i, ""),
    tag,
    releaseUrl: `${RELEASES_URL}/tag/${encodeURIComponent(tag)}`,
    publishedAt,
    assets,
    source: "github",
  };
}

export function getDownloadMirrors(asset: Pick<LatestReleaseData["assets"][number], "url" | "sha256">, tag: string) {
  if (!normalizeSha256(asset.sha256) || !officialFileName(asset.url, tag)) return [];
  return MIRROR_HOSTS.map((host) => ({ host, url: `https://${host}/${asset.url}` }));
}

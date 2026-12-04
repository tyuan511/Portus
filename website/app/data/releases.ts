import { cacheLife } from "next/cache";
import { FALLBACK_RELEASE, GITHUB_REPO, type LatestReleaseData } from "./portus";
import { buildRelease, MIRROR_HOSTS, resolveRelease } from "./releaseAssets";

const MANIFEST_URL = `https://github.com/${GITHUB_REPO}/releases/latest/download/latest.json`;

interface LatestManifestAsset {
  size: number;
  sha256?: string | null;
  url: string;
}

interface LatestManifestPayload {
  tag?: string;
  publishedAt?: string | null;
  assets?: LatestManifestAsset[];
}

interface GitHubAssetPayload {
  size: number;
  digest?: string | null;
  browser_download_url: string;
}

interface GitHubReleasePayload {
  tag_name?: string;
  published_at?: string | null;
  assets?: GitHubAssetPayload[];
}

// Module-level ETag cache for fallback GitHub API calls (304 responses do not consume rate limit).
let cachedEtag: string | null = null;
let cachedRelease: LatestReleaseData | null = null;

async function fetchFromLatestManifest(): Promise<LatestReleaseData | null> {
  const response = await fetch(
    MANIFEST_URL,
    {
      headers: {
        Accept: "application/json",
        "User-Agent": "Portus-Website",
      },
      signal: AbortSignal.timeout(4500),
    }
  );

  if (!response.ok || !isGitHubMetadata(response.url, [
    "github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com",
  ])) {
    return null;
  }

  const payload = (await response.json()) as LatestManifestPayload;
  const tag = payload.tag?.trim();
  if (!tag || !Array.isArray(payload.assets)) return null;

  return buildRelease(tag, payload.assets, payload.publishedAt ?? null);
}

async function fetchFromGitHubApi(): Promise<LatestReleaseData | null> {
  const headers: Record<string, string> = {
    Accept: "application/vnd.github+json",
    "User-Agent": "Portus-Website",
  };

  if (process.env.GITHUB_TOKEN) {
    headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  }
  if (cachedEtag && cachedRelease) {
    headers["If-None-Match"] = cachedEtag;
  }

  const response = await fetch(
    `https://api.github.com/repos/${GITHUB_REPO}/releases/latest`,
    {
      headers,
      signal: AbortSignal.timeout(4500),
    }
  );

  if (!isGitHubMetadata(response.url, ["api.github.com"])) return null;

  if (response.status === 304 && cachedRelease) {
    return cachedRelease;
  }

  if (!response.ok) {
    return null;
  }

  const payload = (await response.json()) as GitHubReleasePayload;
  const tag = payload.tag_name?.trim();
  if (!tag || !Array.isArray(payload.assets)) return null;

  const result = buildRelease(
    tag,
    payload.assets.map((asset) => ({
      url: asset.browser_download_url,
      size: asset.size,
      sha256: asset.digest,
    })),
    payload.published_at ?? null,
  );

  const etag = response.headers.get("etag");
  if (etag) {
    cachedEtag = etag;
    cachedRelease = result;
  }

  return result;
}

function isGitHubMetadata(rawUrl: string, hosts: string[]): boolean {
  const url = new URL(rawUrl);
  return url.protocol === "https:" && !url.port && hosts.includes(url.hostname);
}

async function fetchMirrorTags(): Promise<string[]> {
  const responses = await Promise.allSettled(MIRROR_HOSTS.map(async (host) => {
    const response = await fetch(`https://${host}/${MANIFEST_URL}`, {
      headers: { Accept: "application/json" },
      signal: AbortSignal.timeout(4500),
    });
    if (!response.ok) return null;
    // A mirror may report a release tag, but never provides trusted assets or checksums.
    const { tag } = (await response.json()) as LatestManifestPayload;
    return typeof tag === "string" ? tag.trim() : null;
  }));
  return responses.flatMap((result) => result.status === "fulfilled" && result.value ? [result.value] : []);
}

export async function getLatestRelease(): Promise<LatestReleaseData> {
  "use cache";
  cacheLife({
    stale: 60,
    revalidate: 300,
    expire: 3600,
  });

  return resolveRelease(fetchFromLatestManifest, fetchFromGitHubApi, FALLBACK_RELEASE, fetchMirrorTags);
}

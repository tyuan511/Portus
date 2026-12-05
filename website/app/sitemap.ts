import type { MetadataRoute } from "next";
import { SITE_URL } from "./data/portus";

export default function sitemap(): MetadataRoute.Sitemap {
  const lastModified = new Date("2026-12-05T00:00:00Z");
  const alternates = {
    languages: {
      en: SITE_URL,
      "zh-CN": `${SITE_URL}/zh`,
    },
  };

  return [
    {
      url: SITE_URL,
      lastModified,
      changeFrequency: "weekly",
      priority: 1,
      alternates,
    },
    {
      url: `${SITE_URL}/zh`,
      lastModified,
      changeFrequency: "weekly",
      priority: 0.9,
      alternates,
    },
  ];
}

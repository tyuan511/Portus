import type { MetadataRoute } from "next";
import { SITE_URL } from "./data/portus";

export default function sitemap(): MetadataRoute.Sitemap {
  return [
    {
      url: SITE_URL,
      lastModified: new Date("2026-12-04T00:00:00Z"),
      changeFrequency: "weekly",
      priority: 1,
    },
  ];
}

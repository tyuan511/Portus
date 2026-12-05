import assert from "node:assert/strict";
import test from "node:test";
import {
  buildSiteMetadata,
  buildSoftwareJsonLd,
  getBenchmarks,
  getCompatItems,
  getLocalePath,
  getMcpClients,
  getMcpTools,
  getOppositeLocale,
  getProtocolCategoryOptions,
  getProtocols,
  getShortcuts,
  getShowcaseTabs,
  getSizeComparisons,
  localizeReleaseAsset,
  SITE_COPY,
} from "../app/data/i18n.ts";
import { FALLBACK_RELEASE, SITE_URL } from "../app/data/portus.ts";

test("bilingual locale paths, toggles, metadata, and JSON-LD stay consistent", () => {
  assert.equal(getLocalePath("en"), "/");
  assert.equal(getLocalePath("zh"), "/zh");
  assert.equal(getOppositeLocale("en"), "zh");
  assert.equal(getOppositeLocale("zh"), "en");

  const enMeta = buildSiteMetadata("en");
  const zhMeta = buildSiteMetadata("zh");
  assert.equal(enMeta.alternates?.canonical, "/");
  assert.equal(zhMeta.alternates?.canonical, "/zh");
  assert.deepEqual(enMeta.alternates?.languages, {
    en: "/",
    "zh-CN": "/zh",
    "x-default": "/",
  });
  assert.equal(enMeta.openGraph?.locale, "en_US");
  assert.equal(zhMeta.openGraph?.locale, "zh_CN");

  const enLd = buildSoftwareJsonLd("en");
  const zhLd = buildSoftwareJsonLd("zh");
  assert.equal(enLd.url, SITE_URL);
  assert.equal(zhLd.url, `${SITE_URL}/zh`);
  assert.equal(enLd.inLanguage, "en");
  assert.equal(zhLd.inLanguage, "zh-CN");
  assert.equal(enLd.featureList.length, zhLd.featureList.length);
});

test("both locales expose matching collection counts and localized release assets", () => {
  assert.equal(getShowcaseTabs("en").length, getShowcaseTabs("zh").length);
  assert.equal(getProtocols("en").length, getProtocols("zh").length);
  assert.equal(getProtocolCategoryOptions("en").length, getProtocolCategoryOptions("zh").length);
  assert.equal(getCompatItems("en").length, getCompatItems("zh").length);
  assert.equal(getMcpTools("en").length, getMcpTools("zh").length);
  assert.equal(getMcpClients("en").length, getMcpClients("zh").length);
  assert.equal(getSizeComparisons("en").length, getSizeComparisons("zh").length);
  assert.equal(getBenchmarks("en").length, getBenchmarks("zh").length);
  assert.equal(getShortcuts("en").length, getShortcuts("zh").length);
  assert.equal(SITE_COPY.en.nav.links.length, SITE_COPY.zh.nav.links.length);

  for (const asset of FALLBACK_RELEASE.assets) {
    const enAsset = localizeReleaseAsset(asset, "en");
    const zhAsset = localizeReleaseAsset(asset, "zh");
    assert.equal(enAsset.url, asset.url);
    assert.equal(enAsset.sha256, asset.sha256);
    assert.notEqual(enAsset.buttonLabel, zhAsset.buttonLabel);
    assert.notEqual(enAsset.installNote, zhAsset.installNote);
  }
});

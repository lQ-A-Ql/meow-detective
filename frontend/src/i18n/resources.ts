import zhCN from './zh-CN.json';
import en from './en.json';
import registryBrowserZh from './registry-browser/zh-CN.json';
import registryBrowserEn from './registry-browser/en.json';
import carvingZh from './carving/zh-CN.json';
import carvingEn from './carving/en.json';
import registryHardwareZh from './registry-hardware/zh-CN.json';
import registryHardwareEn from './registry-hardware/en.json';
import appUpdateZh from './app-update/zh-CN.json';
import appUpdateEn from './app-update/en.json';
import logsZh from './logs/zh-CN.json';
import logsEn from './logs/en.json';
import structureRunZh from './structure-run/zh-CN.json';
import structureRunEn from './structure-run/en.json';

/** One composition point for centrally owned, independently maintained copy modules. */
export const i18nTranslations = {
  'zh-CN': {
    ...zhCN,
    registryBrowser: registryBrowserZh,
    carving: carvingZh,
    registryHardware: registryHardwareZh,
    appUpdate: appUpdateZh,
    logs: logsZh,
    structureRun: structureRunZh,
  },
  en: {
    ...en,
    registryBrowser: registryBrowserEn,
    carving: carvingEn,
    registryHardware: registryHardwareEn,
    appUpdate: appUpdateEn,
    logs: logsEn,
    structureRun: structureRunEn,
  },
};

import i18n from '@/i18n';
import en from './i18n/en.json';
import zhCN from './i18n/zh-CN.json';

export const REGISTRY_PREVIEW_NAMESPACE = 'registryBrowserPreview';

i18n.addResourceBundle('en', REGISTRY_PREVIEW_NAMESPACE, en);
i18n.addResourceBundle('zh-CN', REGISTRY_PREVIEW_NAMESPACE, zhCN);

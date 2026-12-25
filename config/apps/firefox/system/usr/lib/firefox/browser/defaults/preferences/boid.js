// Boid's defaults for Firefox. A default, not a user value: what somebody changes in Firefox stays changed.
// Not a user.js in defaults/profile/: Firefox no longer copies that into a new profile (test/firefox-settings-test.sh).
// In browser/defaults/preferences/ and not in defaults/pref/: the latter is read before Firefox's own defaults.
// Nothing about sync, accounts, telemetry or local paths.
pref("browser.uidensity", 2);
pref("sidebar.visibility", "hide-on-close");
pref("sidebar.main.tools", "aichat,syncedtabs,history,bookmarks,opentabs,{446900e4-71c2-419f-a6a7-df9c091e268b},passwords");
pref("browser.uiCustomization.state", "{\"placements\":{\"widget-overflow-fixed-list\":[],\"unified-extensions-area\":[],\"nav-bar\":[\"sidebar-button\",\"back-button\",\"forward-button\",\"stop-reload-button\",\"vertical-spacer\",\"customizableui-special-spring1\",\"urlbar-container\",\"customizableui-special-spring2\",\"downloads-button\",\"ipprotection-button\",\"fxa-toolbar-menu-button\",\"reset-pbm-toolbar-button\",\"fire-button\",\"unified-extensions-button\",\"ublock0_raymondhill_net-browser-action\",\"jid1-mnnxcxisbpnsxq_jetpack-browser-action\",\"gdpr_cavi_au_dk-browser-action\",\"_446900e4-71c2-419f-a6a7-df9c091e268b_-browser-action\",\"addon_darkreader_org-browser-action\",\"_7fb64bcb-eee8-45dd-993a-caf63dca5294_-browser-action\"],\"toolbar-menubar\":[\"menubar-items\"],\"TabsToolbar\":[\"tabbrowser-tabs\",\"new-tab-button\",\"customizableui-special-spring3\",\"alltabs-button\",\"smartwindow-group-tabs-button\",\"ai-window-toggle\"],\"vertical-tabs\":[],\"PersonalToolbar\":[\"personal-bookmarks\"]},\"seen\":[\"reset-pbm-toolbar-button\",\"smartwindow-group-tabs-button\",\"ai-window-toggle\",\"developer-button\",\"screenshot-button\",\"ipprotection-button\",\"ublock0_raymondhill_net-browser-action\",\"jid1-mnnxcxisbpnsxq_jetpack-browser-action\",\"gdpr_cavi_au_dk-browser-action\",\"addon_darkreader_org-browser-action\",\"_446900e4-71c2-419f-a6a7-df9c091e268b_-browser-action\",\"_7fb64bcb-eee8-45dd-993a-caf63dca5294_-browser-action\"],\"dirtyAreaCache\":[\"nav-bar\",\"TabsToolbar\",\"vertical-tabs\",\"toolbar-menubar\",\"PersonalToolbar\",\"unified-extensions-area\"],\"currentVersion\":28,\"newElementCount\":5}");
pref("browser.ml.chat.provider", "https://chatgpt.com");
pref("layout.css.prefers-color-scheme.content-override", 0);
pref("network.dns.disablePrefetch", true);
pref("network.prefetch-next", false);
pref("network.http.speculative-parallel-limit", 0);
pref("privacy.clearOnShutdown_v2.formdata", true);
pref("signon.rememberSignons", false);

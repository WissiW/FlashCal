(() => {
  "use strict";
  const FC = (window.FlashCal = window.FlashCal || {});

  // Minimal fallback palette used only in standalone browser preview; native host pushes OutlookCategoryPalette.AllPresets
  let palette = {
    default: { dark: ["#1B3858", "#2B5B8E", "#4DA3FF", "#EEF5FC", "#B8D3F0"], light: ["#EBF3FC", "#BDD8F4", "#0F6CBD", "#13293F", "#3B5B7A"] },
    preset0: { dark: ["#4D2024", "#7D343A", "#F26B72", "#FDEEEF", "#E8B7BA"], light: ["#FDECEF", "#F4C2C7", "#C4314B", "#42131B", "#7A3440"] },
    preset1: { dark: ["#4D2C16", "#844B24", "#F48D44", "#FDF2EA", "#E9C3A8"], light: ["#FDF1E8", "#F4CBAF", "#CA5010", "#421E08", "#7A4524"] },
    preset3: { dark: ["#473B12", "#7A641E", "#E6BC3C", "#FBF6E6", "#DFD09D"], light: ["#FCF7E3", "#EBDC9B", "#9A7400", "#3D2F05", "#6E5A1E"] },
    preset4: { dark: ["#1B3E28", "#2E6A44", "#4EC978", "#ECF9F0", "#B2DCBF"], light: ["#EBF7EE", "#BBE3C6", "#107C10", "#12381A", "#35643F"] },
    preset5: { dark: ["#153C40", "#24666D", "#3DC1CC", "#EBF9FA", "#AFDCE0"], light: ["#E8F6F7", "#B3DFE3", "#038387", "#0F3438", "#2F6166"] },
    preset7: { dark: ["#1B3858", "#2B5B8E", "#4DA3FF", "#EEF5FC", "#B8D3F0"], light: ["#EBF3FC", "#BDD8F4", "#0F6CBD", "#13293F", "#3B5B7A"] },
    preset8: { dark: ["#372452", "#5D3E8A", "#A87BF2", "#F3EEFC", "#CEBBE9"], light: ["#F3EEFB", "#D6C2F2", "#744DA9", "#2C1847", "#593E7D"] },
    preset9: { dark: ["#4B1F36", "#7E335A", "#E86AA8", "#FCEEF5", "#E5B5CE"], light: ["#FCEBF4", "#F0BED8", "#B4009E", "#42112B", "#783257"] }
  };

  FC.ICS_COLOR_PRESETS = ["preset4", "preset8", "preset1", "preset5", "preset9", "preset3", "preset7"];

  FC.setPaletteFromHost = (hostPalette) => {
    if (!hostPalette || typeof hostPalette !== "object") return;
    const normalized = {};
    for (const [k, v] of Object.entries(hostPalette)) {
      if (v && Array.isArray(v.dark) && v.dark.length >= 5 && Array.isArray(v.light) && v.light.length >= 5) {
        normalized[k.toLowerCase()] = v;
      }
    }
    if (normalized.default) {
      palette = normalized;
    }
  };

  FC.getEventColors = (preset, resolvedTheme) => {
    const key = (preset || "default").toLowerCase();
    const entry = palette[key] || palette.default;
    const arr = resolvedTheme === "light" ? entry.light : entry.dark;
    return {
      surface: arr[0],
      border: arr[1],
      accent: arr[2],
      text: arr[3],
      muted: arr[4]
    };
  };

  FC.applyEventColorVars = (el, preset, resolvedTheme) => {
    const c = FC.getEventColors(preset, resolvedTheme);
    el.style.setProperty("--ev-surface", c.surface);
    el.style.setProperty("--ev-border", c.border);
    el.style.setProperty("--ev-accent", c.accent);
    el.style.setProperty("--ev-text", c.text);
    el.style.setProperty("--ev-muted", c.muted);
  };

  FC.getCalendarAccent = (cal, resolvedTheme) => {
    if (!cal) return FC.getEventColors("default", resolvedTheme).accent;
    if (cal.colorToken && palette[cal.colorToken.toLowerCase()]) {
      return FC.getEventColors(cal.colorToken, resolvedTheme).accent;
    }
    if (cal.colorToken && /^#[0-9a-f]{3,8}$/i.test(cal.colorToken)) {
      return cal.colorToken;
    }
    return FC.getEventColors("default", resolvedTheme).accent;
  };

  FC.getJoinLabel = (joinUrl, tr) => {
    if (!joinUrl) return tr.joinShort;
    try {
      const host = new URL(joinUrl).hostname.toLowerCase();
      if (host.includes("teams.")) return tr.joinTeams;
      if (host === "meet.google.com") return tr.joinMeet;
      if (host === "zoom.us" || host.endsWith(".zoom.us")) return tr.joinZoom;
      if (host === "webex.com" || host.endsWith(".webex.com")) return tr.joinWebex;
    } catch {
      // Fall back to generic label
    }
    return tr.joinShort;
  };
})();

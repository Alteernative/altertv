export const THEMES = [
  { id: "regie", name: "Régie", desc: "Broadcast control room. Graphite, tally amber, timecode mono, hard edges.", sw: ["#0E0E0C", "#FFB000", "#ECE7DC", "#FF3B1F"] },
  { id: "listings", name: "Listings", desc: "Printed TV magazine. Newsprint, serif titles, ruled grid, vermilion.", sw: ["#F3EFE6", "#C8341C", "#1B1A17", "#D8D0BF"] },
  { id: "cinema", name: "Cinema", desc: "Living-room 10-ft UI. Pure black, white focus, artwork brings the colour.", sw: ["#000000", "#F4F3EF", "#1E1E1E", "#E5484D"] },
  { id: "v1", name: "Original", desc: "The first draft, kept for comparison. Inter, blue accent, glass.", sw: ["#0B0F14", "#3B82F6", "#E6EDF3", "#8B5CF6"] },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];
export type Density = "compact" | "comfortable" | "tv";

export const readTheme = (): ThemeId => {
  const t = localStorage.getItem("iptv-theme");
  return (THEMES.find(x => x.id === t)?.id ?? "regie") as ThemeId;
};

export const readDensity = (): Density => {
  const d = localStorage.getItem("iptv-density");
  return d === "compact" || d === "tv" ? d : "comfortable";
};

export const applyLook = (theme: ThemeId, density: Density) => {
  document.documentElement.dataset.theme = theme;
  document.documentElement.dataset.density = density;
  localStorage.setItem("iptv-theme", theme);
  localStorage.setItem("iptv-density", density);
};

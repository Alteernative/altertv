/** The Search country buttons until the user picks their own. */
export const DEFAULT_COUNTRIES = ["FR", "UK", "BE", "DE", "US"];

/** Names for the country codes playlists put in front of group names ("FR ❖ GENERALE"). */
const NAMES: Record<string, string> = {
  FR: "France", BE: "Belgium", CH: "Switzerland", LU: "Luxembourg", NL: "Netherlands", DE: "Germany", AT: "Austria",
  UK: "United Kingdom", IE: "Ireland", US: "United States", CA: "Canada", ES: "Spain", PT: "Portugal", IT: "Italy",
  GR: "Greece", TR: "Turkey", PL: "Poland", RO: "Romania", BG: "Bulgaria", HU: "Hungary", CZ: "Czechia", SK: "Slovakia",
  SE: "Sweden", SW: "Sweden", NO: "Norway", DK: "Denmark", FI: "Finland", IS: "Iceland", RU: "Russia", UA: "Ukraine",
  LT: "Lithuania", AL: "Albania", MT: "Malta", CY: "Cyprus", GE: "Georgia", AM: "Armenia", IR: "Iran", IL: "Israel",
  KU: "Kurdish", AFGH: "Afghanistan", AR: "Arabic", MA: "Morocco", DZ: "Algeria", TN: "Tunisia", AF: "Africa",
  IN: "India", PK: "Pakistan", AS: "Asia", CN: "China", TH: "Thailand", VN: "Vietnam", MY: "Malaysia", ID: "Indonesia",
  AU: "Australia", NZ: "New Zealand", BR: "Brazil", MX: "Mexico", ARG: "Argentina", CO: "Colombia", UY: "Uruguay",
  SR: "Suriname", SLV: "El Salvador", HN: "Honduras", DO: "Dominican Republic", HT: "Haiti", LAT: "Latino",
  CAR: "Caribbean", EXYU: "Ex-Yugoslavia", REU: "Réunion", ALL: "Music", VIP: "VIP events",
};

export function countryLabel(cc: string) {
  if (!cc) return "Other";
  return NAMES[cc.toUpperCase()] ?? cc;
}

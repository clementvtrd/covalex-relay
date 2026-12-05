use std::{collections::HashMap, fs::File, io::{self, BufRead, BufReader}, path::Path};

const LOCALIZATION: &str = "data/Localization/french_(france)/global.ini";

#[derive(Default)]
pub(crate) struct Resources(HashMap<String, String>);

impl Resources {
    pub(crate) fn for_log(log: &Path) -> Self {
        log.parent()
            .and_then(|folder| File::open(folder.join(LOCALIZATION)).ok())
            .and_then(|file| Self::read(BufReader::new(file)).ok())
            .unwrap_or_default()
    }

    fn read(reader: impl BufRead) -> io::Result<Self> {
        let mut names = HashMap::new();
        for line in reader.lines() {
            let line = line?;
            let Some((key, value)) = line.trim_start_matches('\u{feff}').split_once('=') else { continue; };
            let key = key.strip_suffix(",P").unwrap_or(key);
            let Some(commodity) = key.strip_prefix("items_commodities_") else { continue; };
            let value = value.trim();
            if !commodity.ends_with("_desc") && !value.is_empty() && !value.starts_with('@') {
                names.insert(compact(commodity), value.to_owned());
            }
        }
        Ok(Self(names))
    }

    pub(crate) fn name(&self, contract: &str) -> Option<&str> {
        let mut parts = contract.strip_prefix("HaulCargo_")?.split('_');
        let _route = parts.next()?;
        let category = parts.next()?;
        let commodity = parts.next()?;
        let region = parts.next()?;
        let region_known = ["Stanton", "Pyro", "Nyx"].into_iter().any(|system| {
            region.strip_prefix(system).is_some_and(|suffix| suffix.bytes().all(|c| c.is_ascii_digit()))
        });
        if commodity == "Mixed" || !region_known {
            return None;
        }
        let mut key = compact(commodity);
        if category == "RawOre" {
            key.push_str("raw");
        }
        self.0.get(&key).map(String::as_str)
    }
}

fn compact(key: &str) -> String {
    key.bytes().filter(u8::is_ascii_alphanumeric).map(|c| char::from(c.to_ascii_lowercase())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_raw_variants_and_localized_commodity_keys() {
        let ini = "\u{feff}items_commodities_quartz=Quartz\nitems_commodities_quartz_raw=Quartz (Brut)\n\
                   items_commodities_pressurized_ice,P=Glace pressurisée\nitems_commodities_silicon=Silicon\n";
        let resources = Resources::read(ini.as_bytes()).unwrap();
        assert_eq!(resources.name("HaulCargo_AToB_RawOre_Quartz_Stanton1_SupplyGrade"), Some("Quartz (Brut)"));
        assert_eq!(resources.name("HaulCargo_AToB_RefinedOre_Quartz_Stanton_SupplyGrade1"), Some("Quartz"));
        assert_eq!(resources.name("HaulCargo_AToB_Processed_PressurizedIce_Stanton_SmallGrade"), Some("Glace pressurisée"));
        assert_eq!(resources.name("HaulCargo_AToB_NonMetal_Silicon_Stanton1_SmallGrade"), Some("Silicon"));
        assert_eq!(resources.name("HaulCargo_SingleToMulti3_Processed_Mixed_PressIceProcFood_Stanton1_SmallGrade1"), None);
        assert_eq!(resources.name("HaulCargo_AToB_RawOre_Silicon_Stanton1_SmallGrade"), None);
    }
}

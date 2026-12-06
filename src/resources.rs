use std::{collections::HashMap, fs::File, io::{self, BufRead, BufReader}, path::Path};

const LOCALIZATION: &str = "data/Localization/french_(france)/global.ini";
const ENGLISH_LOCALIZATIONS: [&str; 3] = [
    "data/Localization/english/global.ini",
    "data/Localization/english_(united_states)/global.ini",
    "data/Localization/english_(united_kingdom)/global.ini",
];
const COMMODITIES: &[(&str, &str, &str)] = &[
    ("copperore", "Copper (Ore)", "Cuivre (Brut)"),
    ("copper", "Copper", "Cuivre"),
    ("silicon", "Silicon", "Silicium"),
    ("waste", "Waste", "Déchets"),
    ("pressurizedice", "Pressurized Ice", "Glace pressurisée"),
    ("processedfood", "Processed Food", "Aliments transformés"),
];

#[derive(Default)]
pub(crate) struct Resources {
    french: HashMap<String, String>,
    english: HashMap<String, String>,
}

impl Resources {
    pub(crate) fn objective_name<'a>(
        &'a self, objective: &'a star_citizen_hauling::parser::Objective, recorded: Option<&'a str>,
    ) -> Option<&'a str> {
        if let Some(recorded) = recorded {
            return Some(self.french_label(recorded));
        }
        if objective.operation == star_citizen_hauling::parser::Operation::Dropoff
            && objective.contract.contains("_Mixed_")
        {
            return Some("Ressource à identifier");
        }
        self.name(&objective.contract)
    }

    pub(crate) fn for_log(log: &Path) -> Self {
        let Some(folder) = log.parent() else { return Self::default(); };
        let load = |relative| File::open(folder.join(relative)).ok()
            .and_then(|file| Self::read_names(BufReader::new(file)).ok());
        Self {
            french: load(LOCALIZATION).unwrap_or_default(),
            english: ENGLISH_LOCALIZATIONS.into_iter().find_map(load).unwrap_or_default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn read(reader: impl BufRead) -> io::Result<Self> {
        Ok(Self { french: Self::read_names(reader)?, ..Self::default() })
    }

    fn read_names(reader: impl BufRead) -> io::Result<HashMap<String, String>> {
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
        Ok(names)
    }

    fn by_id(&self, id: &str) -> Option<&str> {
        let known = COMMODITIES.iter().find(|&&(key, _, _)| id == key);
        let french = self.french.get(id).map(String::as_str);
        if let Some(&(_, english, fallback)) = known {
            return french.filter(|name| !name.eq_ignore_ascii_case(english)).or(Some(fallback));
        }
        french
    }

    pub(crate) fn french_label<'a>(&'a self, observed: &'a str) -> &'a str {
        let observed = observed.trim();
        let mut ids = self.english.iter().chain(&self.french)
            .filter(|(_, label)| label.eq_ignore_ascii_case(observed))
            .map(|(id, _)| id.as_str())
            .chain(COMMODITIES.iter().filter_map(|&(id, english, french)| {
                (english.eq_ignore_ascii_case(observed) || french.eq_ignore_ascii_case(observed)).then_some(id)
            }));
        if let Some(id) = ids.next() {
            return if ids.all(|candidate| candidate == id) { self.by_id(id).unwrap_or(observed) } else { observed };
        }
        let id = compact(observed);
        if id == "processedfoods" {
            return self.by_id("processedfood").unwrap_or(observed);
        }
        self.by_id(&id).unwrap_or(observed)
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
        if commodity == "Mixed" {
            return Some(match region {
                "PressIceProcFood" => "Glace pressurisée et aliments transformés",
                _ => "Cargaison mixte",
            });
        }
        if !region_known {
            return None;
        }
        let key = compact(commodity);
        if category == "RawOre" {
            return self.by_id(&format!("raw{key}"))
                .or_else(|| self.by_id(&format!("{key}raw")))
                .or_else(|| self.by_id(&format!("{key}ore")));
        }
        self.by_id(&key)
    }
}

fn compact(key: &str) -> String {
    key.bytes().filter(u8::is_ascii_alphanumeric).map(|c| char::from(c.to_ascii_lowercase())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_english_and_french_labels_using_the_same_game_id() {
        let french = Resources::read_names("items_commodities_example=Ressource française\n".as_bytes()).unwrap();
        let english = Resources::read_names("items_commodities_example=English resource\n".as_bytes()).unwrap();
        let resources = Resources { french, english };
        assert_eq!(resources.french_label("English resource"), "Ressource française");
        assert_eq!(resources.french_label("Ressource française"), "Ressource française");
        assert_eq!(resources.french_label("copper (ore)"), "Cuivre (Brut)");
    }

    #[test]
    fn uses_raw_variants_and_localized_commodity_keys() {
        let ini = "\u{feff}items_commodities_quartz=Quartz\nitems_commodities_quartz_raw=Quartz (Brut)\n\
                   items_commodities_pressurized_ice,P=Glace pressurisée\nitems_commodities_silicon=Silicon\n\
                   items_commodities_copper=Copper\nitems_commodities_copper_ore=Copper (Ore)\n\
                   items_commodities_iron_ore=Minerai de fer\n";
        let resources = Resources::read(ini.as_bytes()).unwrap();
        assert_eq!(resources.name("HaulCargo_AToB_RawOre_Quartz_Stanton1_SupplyGrade"), Some("Quartz (Brut)"));
        assert_eq!(resources.name("HaulCargo_AToB_RefinedOre_Quartz_Stanton_SupplyGrade1"), Some("Quartz"));
        assert_eq!(resources.name("HaulCargo_AToB_Processed_PressurizedIce_Stanton_SmallGrade"), Some("Glace pressurisée"));
        assert_eq!(resources.name("HaulCargo_AToB_NonMetal_Silicon_Stanton1_SmallGrade"), Some("Silicium"));
        assert_eq!(resources.name("HaulCargo_Multi4ToSingle_Waste_Waste_Stanton1_SmallGrade"), Some("Déchets"));
        assert_eq!(resources.name("HaulCargo_SingleToMulti3_Processed_Mixed_PressIceProcFood_Stanton1_SmallGrade1"), Some("Glace pressurisée et aliments transformés"));
        assert_eq!(resources.name("HaulCargo_AToB_RawOre_Silicon_Stanton1_SmallGrade"), None);
        assert_eq!(resources.name("HaulCargo_AToB_RawOre_Copper_Stanton1_SupplyGrade"), Some("Cuivre (Brut)"));
        assert_eq!(resources.name("HaulCargo_AToB_RefinedOre_Copper_Stanton1_SupplyGrade"), Some("Cuivre"));
        assert_eq!(resources.name("HaulCargo_AToB_RawOre_Iron_Stanton1_SupplyGrade"), Some("Minerai de fer"));
    }
}

//! waybar's `menu-file` (NORE-251): a GtkBuilder XML file with a `GtkMenu` whose id is `menu`.
//! Items are `GtkMenuItem` (also the check, radio and image kinds) with a `label` property, and
//! `GtkSeparatorMenuItem`; an item's submenu is a nested `GtkMenu` (as a `submenu` child or
//! property). The ids link items to `menu-actions`.

use roxmltree::{Document, Node};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    Item {
        /// The GtkBuilder id: the key into `menu-actions`.
        id: String,
        label: String,
        children: Vec<MenuItem>,
    },
    Separator,
}

fn is_object(n: &Node, class: &str) -> bool {
    n.has_tag_name("object") && n.attribute("class") == Some(class)
}

/// A property's text (`<property name="label">Suspend</property>`).
fn property<'a>(obj: &'a Node, name: &str) -> Option<&'a str> {
    obj.children()
        .find(|c| c.has_tag_name("property") && c.attribute("name") == Some(name))
        .and_then(|p| p.text())
}

/// The `GtkMenu` objects directly under `obj` (through `child` or `property` wrappers).
fn submenu<'a, 'i>(obj: &Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    obj.children()
        .filter(|c| c.has_tag_name("child") || c.has_tag_name("property"))
        .flat_map(|c| c.children())
        .find(|o| is_object(o, "GtkMenu"))
}

fn items(menu: &Node) -> Vec<MenuItem> {
    menu.children()
        .filter(|c| c.has_tag_name("child"))
        .flat_map(|c| c.children().filter(|o| o.has_tag_name("object")))
        .filter_map(|o| {
            let class = o.attribute("class").unwrap_or_default();
            if class == "GtkSeparatorMenuItem" {
                return Some(MenuItem::Separator);
            }
            if !class.ends_with("MenuItem") {
                return None;
            }
            if property(&o, "visible").is_some_and(|v| v.trim() == "False" || v.trim() == "false") {
                return None;
            }
            let mut label = property(&o, "label").unwrap_or_default().to_string();
            if property(&o, "use_underline")
                .or(property(&o, "use-underline"))
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
            {
                // A mnemonic: `_Suspend` → `Suspend`, `__` → `_`.
                label = label
                    .replace("__", "\u{0}")
                    .replace('_', "")
                    .replace('\u{0}', "_");
            }
            Some(MenuItem::Item {
                id: o.attribute("id").unwrap_or_default().to_string(),
                label,
                children: submenu(&o).map(|m| items(&m)).unwrap_or_default(),
            })
        })
        .collect()
}

/// The items of the `GtkMenu` with id `menu`.
pub fn parse(xml: &str) -> Result<Vec<MenuItem>, String> {
    let doc = Document::parse(xml).map_err(|e| e.to_string())?;
    let menu = doc
        .descendants()
        .find(|n| n.has_tag_name("object") && n.attribute("id") == Some("menu"))
        .ok_or("no object with id \"menu\"")?;
    Ok(items(&menu))
}

#[cfg(test)]
mod tests {
    use super::*;

    // waybar's man page example, plus a submenu and a mnemonic.
    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<interface>
  <object class="GtkMenu" id="menu">
    <child><object class="GtkMenuItem" id="suspend"><property name="label">Suspend</property></object></child>
    <child><object class="GtkMenuItem" id="hibernate"><property name="label" translatable="yes">_Hibernate</property><property name="use_underline">True</property></object></child>
    <child><object class="GtkSeparatorMenuItem" id="delimiter1"/></child>
    <child>
      <object class="GtkMenuItem" id="more">
        <property name="label">More</property>
        <child type="submenu">
          <object class="GtkMenu" id="sub">
            <child><object class="GtkCheckMenuItem" id="reboot"><property name="label">Reboot</property></object></child>
          </object>
        </child>
      </object>
    </child>
    <child><object class="GtkMenuItem" id="hidden"><property name="label">x</property><property name="visible">False</property></object></child>
  </object>
</interface>"#;

    #[test]
    fn parses_gtkbuilder_menus() {
        let m = parse(XML).unwrap();
        assert_eq!(m.len(), 4);
        assert_eq!(
            m[0],
            MenuItem::Item {
                id: "suspend".into(),
                label: "Suspend".into(),
                children: vec![]
            }
        );
        assert!(matches!(&m[1], MenuItem::Item { label, .. } if label == "Hibernate"));
        assert_eq!(m[2], MenuItem::Separator);
        let MenuItem::Item { children, .. } = &m[3] else {
            panic!()
        };
        assert!(matches!(&children[0], MenuItem::Item { id, .. } if id == "reboot"));
        assert!(parse("<interface/>").is_err());
        assert!(parse("not xml").is_err());
    }
}

#[cfg(test)]
mod example {
    #[test]
    fn power_menu_example_parses() {
        let xml = include_str!("../../../docs/examples/power_menu.xml");
        let m = super::parse(xml).unwrap();
        assert_eq!(m.len(), 6);
    }
}

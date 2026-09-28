use super::*;
use document_export::{BoardCard, BoardChecklistItem, BoardColumn, BoardDocument, BoardProperty};
use storage::board::properties::{PropertyKey, PropertyValue};

impl BoardView {
    pub fn export_snapshot(&self, title: &str) -> Option<BoardDocument> {
        self.data.board_id?;
        if self.mutation.loaded_generation.is_none() || self.mutation.load_error.is_some() {
            return None;
        }

        let view_name = self
            .properties
            .active_view_id
            .and_then(|view_id| {
                self.properties
                    .saved_views
                    .iter()
                    .find(|view| view.id == view_id)
            })
            .map(|view| view.name.clone())
            .unwrap_or_else(|| "All cards".to_string());

        let columns = self
            .data
            .lists
            .iter()
            .map(|list| {
                let mut entries = list
                    .entries
                    .iter()
                    .filter(|entry| self.entry_matches_filters(entry))
                    .collect::<Vec<_>>();
                entries.sort_by(|left, right| self.compare_entries_for_active_sort(left, right));

                BoardColumn {
                    title: list.title.to_string(),
                    cards: entries
                        .into_iter()
                        .map(|entry| self.export_card(entry))
                        .collect(),
                }
            })
            .collect();

        Some(BoardDocument {
            title: title.to_string(),
            view_name,
            columns,
        })
    }

    fn export_card(&self, entry: &BoardCardState) -> BoardCard {
        let properties = self
            .properties
            .active_view_config
            .visible_properties
            .iter()
            .filter_map(|key| self.export_property(entry, key))
            .collect();
        let mut checklist = entry.checklist_items.iter().collect::<Vec<_>>();
        checklist.sort_by_key(|item| (item.position, item.id));
        let mut attachments = entry
            .attachments
            .iter()
            .map(|attachment| attachment.file_name.to_string())
            .collect::<Vec<_>>();
        attachments.sort();

        BoardCard {
            title: entry.title.to_string(),
            description: entry.description.to_string(),
            properties,
            checklist: checklist
                .into_iter()
                .map(|item| BoardChecklistItem {
                    title: item.title.to_string(),
                    checked: item.checked,
                })
                .collect(),
            attachments,
        }
    }

    fn export_property(&self, entry: &BoardCardState, key: &PropertyKey) -> Option<BoardProperty> {
        match key {
            PropertyKey::DueDate => entry.due_on.as_deref().map(|value| BoardProperty {
                name: "Due date".to_string(),
                value: display_date(value),
            }),
            PropertyKey::Labels if !entry.labels.is_empty() => Some(BoardProperty {
                name: "Labels".to_string(),
                value: entry
                    .labels
                    .iter()
                    .map(|label| label.name.as_ref())
                    .collect::<Vec<_>>()
                    .join(", "),
            }),
            PropertyKey::Labels => None,
            PropertyKey::RelatedNotes if !entry.related_notes.is_empty() => {
                let count = entry.related_notes.len();
                Some(BoardProperty {
                    name: "Related notes".to_string(),
                    value: format!("{count}"),
                })
            }
            PropertyKey::RelatedNotes => None,
            PropertyKey::Custom(property_id) => {
                let property = self
                    .properties
                    .data
                    .definitions
                    .iter()
                    .find(|property| property.id == *property_id)?;
                let value = self
                    .properties
                    .values
                    .get(&(i64::from(entry.id), *property_id))?;
                Some(BoardProperty {
                    name: property.name.clone(),
                    value: match value {
                        PropertyValue::Text(value) | PropertyValue::Url(value) => value.clone(),
                        PropertyValue::Number(value) => value.to_string(),
                        PropertyValue::Checkbox(value) => {
                            if *value { "Yes" } else { "No" }.to_string()
                        }
                        PropertyValue::Date(value) => display_date(value),
                        PropertyValue::Select(option_id) => property
                            .options
                            .iter()
                            .find(|option| option.id == *option_id)
                            .map(|option| option.name.clone())
                            .unwrap_or_else(|| option_id.to_string()),
                    },
                })
            }
        }
    }
}

fn display_date(value: &str) -> String {
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map(|date| date.format("%b %-d, %Y").to_string())
        .unwrap_or_else(|_| value.to_string())
}

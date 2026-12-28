use super::*;
use document_export::{
    BoardCard, BoardChecklistItem, BoardColumn, BoardDocument, BoardProperty, EmbeddedBoard,
    EmbeddedCard, EmbeddedList,
};
use storage::board::{
    projection::{BoardViewProjection, ProjectedCard},
    properties::{PropertyKey, PropertyValue},
};

impl BoardView {
    pub fn wikilink_resolver(&self) -> workspace::WikiLinkResolver {
        let catalog = self.related_notes.reference_catalog.clone();
        let project_id = self.data.board_id.and_then(|board_id| {
            let board = storage::workspace::links::WorkspaceItemRef {
                kind: storage::workspace::links::WorkspaceItemKind::Board,
                id: i64::from(board_id),
            };
            catalog.item(board)?.project_id
        });
        workspace::WikiLinkResolver::from_workspace_catalog(project_id, catalog)
    }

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

/// The board view embedded in a note, with the details its cards show there.
pub fn export_embedded_view(view: &BoardViewProjection) -> EmbeddedBoard {
    let view_name = view.view_name.as_deref().unwrap_or("All cards");
    EmbeddedBoard {
        title: format!("{} · {view_name}", view.board_title),
        lists: view
            .lists
            .iter()
            .map(|list| EmbeddedList {
                title: list.title.clone(),
                cards: list
                    .cards
                    .iter()
                    .map(|card| EmbeddedCard {
                        title: card.title.clone(),
                        details: embedded_card_details(card, &view.visible_properties),
                    })
                    .collect(),
            })
            .collect(),
        omitted_cards: view.remaining_card_count,
    }
}

fn embedded_card_details(card: &ProjectedCard, visible: &[PropertyKey]) -> Vec<String> {
    let mut details = Vec::new();
    if visible.contains(&PropertyKey::DueDate)
        && let Some(due_on) = &card.due_on
    {
        details.push(format!("Due {}", display_date(due_on)));
    }
    if visible.contains(&PropertyKey::Labels) && !card.labels.is_empty() {
        details.push(card.labels.join(", "));
    }
    if visible.contains(&PropertyKey::RelatedNotes) {
        match card.related_note_count {
            0 => {}
            1 => details.push("1 note".to_string()),
            count => details.push(format!("{count} notes")),
        }
    }
    let custom = card.custom_properties.iter();
    details.extend(custom.map(|(name, value)| format!("{name}: {value}")));
    details
}

fn display_date(value: &str) -> String {
    chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map(|date| date.format("%b %-d, %Y").to_string())
        .unwrap_or_else(|_| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::export_embedded_view;
    use storage::board::{
        projection::{BoardViewProjection, ProjectedCard, ProjectedList},
        properties::PropertyKey,
    };

    fn card(title: &str) -> ProjectedCard {
        ProjectedCard {
            id: 1,
            title: title.to_string(),
            due_on: Some("2027-01-05".to_string()),
            labels: vec!["Design".to_string(), "Urgent".to_string()],
            related_note_count: 2,
            custom_properties: vec![("Owner".to_string(), "Ada".to_string())],
        }
    }

    fn view(visible_properties: Vec<PropertyKey>) -> BoardViewProjection {
        BoardViewProjection {
            board_id: 1,
            board_title: "Roadmap".to_string(),
            view_id: None,
            view_name: None,
            compact_cards: false,
            visible_properties,
            lists: vec![ProjectedList {
                id: 1,
                title: "Doing".to_string(),
                cards: vec![card("Ship it")],
            }],
            matching_card_count: 4,
            remaining_card_count: 3,
        }
    }

    #[test]
    fn embedded_views_name_only_the_visible_card_details() {
        let all = export_embedded_view(&view(vec![
            PropertyKey::DueDate,
            PropertyKey::Labels,
            PropertyKey::RelatedNotes,
        ]));
        assert_eq!(all.title, "Roadmap · All cards");
        assert_eq!(all.omitted_cards, 3);
        assert_eq!(
            all.lists[0].cards[0].details,
            ["Due Jan 5, 2027", "Design, Urgent", "2 notes", "Owner: Ada"]
        );

        let labels = export_embedded_view(&view(vec![PropertyKey::Labels]));
        assert_eq!(
            labels.lists[0].cards[0].details,
            ["Design, Urgent", "Owner: Ada"]
        );
    }
}

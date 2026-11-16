//! Conflict notices for the package screen.
//!
//! A notice is a read-only explanation. It never grants ownership, changes the
//! desired set, or merges two attributes; every comparison below uses the exact
//! attribute string. Display names are used only to explain a conflict.

use nhs_core::catalog::Catalog;

use crate::PackageHit;

/// Every conflict class the package screen can explain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoticeCode {
    /// The attribute is already in the NHS-managed block.
    AlreadyManaged,
    /// The attribute is already an explicit addition in this selection.
    AlreadyAdded,
    /// A managed attribute has the same display name but a different attr.
    SameName,
    /// A defensive remove named an attribute outside the managed block.
    NotManaged,
}

impl NoticeCode {
    /// Stable key used by the bridge and the translated UI.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::AlreadyManaged => "already_managed",
            Self::AlreadyAdded => "already_added",
            Self::SameName => "same_name",
            Self::NotManaged => "not_managed",
        }
    }
}

/// One beginner-facing notice, keyed by exact attribute.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Notice {
    pub code: NoticeCode,
    pub attr: String,
    /// Catalogue display name when one is known.
    pub name: Option<String>,
    /// Managed attributes involved in a same-name notice; empty otherwise.
    pub related_attrs: Vec<String>,
}

/// Notices that follow directly from the current hits, managed set and
/// additions. `not_managed` is event-derived and added by the app.
#[must_use]
pub fn conflict_notices(
    catalog: &Catalog,
    managed: &[String],
    additions: &[String],
    removals: &[String],
    hits: &[PackageHit],
) -> Vec<Notice> {
    let mut notices = Vec::new();
    for hit in hits {
        if additions.iter().any(|added| added == &hit.attr) {
            notices.push(Notice {
                code: NoticeCode::AlreadyAdded,
                attr: hit.attr.clone(),
                name: Some(hit.name.clone()),
                related_attrs: Vec::new(),
            });
        }
        if managed.iter().any(|owned| owned == &hit.attr)
            && !removals.iter().any(|removed| removed == &hit.attr)
        {
            notices.push(Notice {
                code: NoticeCode::AlreadyManaged,
                attr: hit.attr.clone(),
                name: Some(hit.name.clone()),
                related_attrs: Vec::new(),
            });
        }

        // Compare display names only to explain a conflict. A managed attr
        // outside the catalogue has no name and therefore never produces one.
        let mut related: Vec<String> = managed
            .iter()
            .filter(|owned| *owned != &hit.attr)
            .filter(|owned| !removals.iter().any(|removed| removed == *owned))
            .filter(|owned| {
                catalog
                    .entry(owned)
                    .is_some_and(|entry| entry.name == hit.name)
            })
            .cloned()
            .collect();
        related.sort_unstable();
        related.dedup();
        if !related.is_empty() {
            notices.push(Notice {
                code: NoticeCode::SameName,
                attr: hit.attr.clone(),
                name: Some(hit.name.clone()),
                related_attrs: related,
            });
        }
    }
    notices.sort();
    notices.dedup();
    notices
}

/// A notice for one attr, with the catalogue name when the attr is known.
#[must_use]
pub fn notice_for(catalog: &Catalog, code: NoticeCode, attr: &str) -> Notice {
    Notice {
        code,
        attr: attr.to_string(),
        name: catalog.entry(attr).map(|entry| entry.name.clone()),
        related_attrs: Vec::new(),
    }
}

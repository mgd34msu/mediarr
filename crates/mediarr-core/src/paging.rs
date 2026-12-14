//! Paging, the same for every list that is read a page at a time.

use crate::error::{Error, Result};

/// The most records one page can hold. A larger size that is asked for counts as this one.
pub const MAX_PAGE_SIZE: u64 = 1000;

/// The highest page number there is. With the largest page this is far beyond any list a
/// database can hold, and every number up to it can be turned into a position in the list.
pub const MAX_PAGE: u64 = 1_000_000_000_000;

/// Which part of a list is asked for: the page, counted from 1, and how many records a page
/// holds.
///
/// A page of 0 counts as the first and a size outside 1 to [`MAX_PAGE_SIZE`] is brought into
/// that range, so a careless caller still gets a page. A page number above [`MAX_PAGE`] is
/// refused: there is no such page in any list, and the position it stands for is not a number
/// a database can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paging {
    page: u64,
    page_size: u64,
}

impl Paging {
    pub fn new(page: u64, page_size: u64) -> Result<Self> {
        if page > MAX_PAGE {
            return Err(Error::invalid(format!("there is no page {page}: the highest page is {MAX_PAGE}")));
        }
        let paging = Self { page: page.max(1), page_size: page_size.clamp(1, MAX_PAGE_SIZE) };
        // The limits above keep this in range; the arithmetic is checked all the same, so that
        // a limit changed later cannot turn into a wrong page or a crash.
        paging.position()?;
        Ok(paging)
    }

    pub fn page(&self) -> u64 {
        self.page
    }

    pub fn page_size(&self) -> u64 {
        self.page_size
    }

    fn position(&self) -> Result<u64> {
        (self.page - 1)
            .checked_mul(self.page_size)
            .filter(|offset| {
                i64::try_from(*offset).is_ok_and(|o| o.checked_add(self.page_size as i64).is_some())
            })
            .ok_or_else(|| {
                Error::invalid(format!("there is no page {} of {} records", self.page, self.page_size))
            })
    }

    /// How many records come before the page.
    pub fn offset(&self) -> u64 {
        // `new` has shown that this is in range.
        (self.page - 1).saturating_mul(self.page_size)
    }

    /// One page of `total` records.
    pub fn page_of<T>(&self, total: u64, records: Vec<T>) -> Page<T> {
        Page { page: self.page, page_size: self.page_size, total, records }
    }
}

/// Reads a count given in a request: a whole number from 0 up to the largest the API
/// describes (`int64`). Larger numbers fit the type the count is kept in, but the description
/// says no such number is taken, so none is.
///
/// For a field of a request: `#[serde(deserialize_with = "mediarr_core::paging::count")]`.
pub fn count<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<u64, D::Error> {
    let value = <u64 as serde::Deserialize>::deserialize(deserializer)?;
    if i64::try_from(value).is_err() {
        return Err(serde::de::Error::custom(format!(
            "{value} is larger than any count: the largest is {}",
            i64::MAX
        )));
    }
    Ok(value)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub page: u64,
    pub page_size: u64,
    pub total: u64,
    pub records: Vec<T>,
}

// Written out rather than derived: the derive would copy the whole description of `T` into
// every kind of page, where this names it. A page of titles is described as `Page_Title`.
impl<T: utoipa::ToSchema> utoipa::PartialSchema for Page<T> {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        use utoipa::openapi::schema::{ArrayBuilder, ObjectBuilder, Ref};

        let count = <u64 as utoipa::PartialSchema>::schema;
        ObjectBuilder::new()
            .description(Some("One page of a longer list."))
            .property("page", count())
            .required("page")
            .property("pageSize", count())
            .required("pageSize")
            .property("total", count())
            .required("total")
            .property("records", ArrayBuilder::new().items(Ref::from_schema_name(T::name())))
            .required("records")
            .into()
    }
}

impl<T: utoipa::ToSchema> utoipa::ToSchema for Page<T> {
    fn name() -> std::borrow::Cow<'static, str> {
        format!("Page_{}", T::name()).into()
    }

    fn schemas(schemas: &mut Vec<(String, utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>)>) {
        schemas.push((T::name().into_owned(), T::schema()));
        T::schemas(schemas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn careless_numbers_are_brought_into_range() {
        let paging = Paging::new(0, 0).unwrap();
        assert_eq!((paging.page(), paging.page_size(), paging.offset()), (1, 1, 0));
        let paging = Paging::new(3, 5_000_000).unwrap();
        assert_eq!((paging.page(), paging.page_size(), paging.offset()), (3, 1000, 2000));
        assert_eq!(Paging::new(7, 50).unwrap().offset(), 300);
    }

    #[test]
    fn every_page_up_to_the_highest_has_a_position_and_none_beyond_it_exists() {
        for size in [0, 1, 3, 50, 1000, u64::MAX] {
            let last = Paging::new(MAX_PAGE, size).unwrap();
            assert_eq!(last.offset(), (MAX_PAGE - 1) * size.clamp(1, MAX_PAGE_SIZE));
            assert!(i64::try_from(last.offset() + last.page_size()).is_ok());
            for page in
                [MAX_PAGE + 1, 368_934_881_474_191_032, i64::MAX as u64, u64::MAX / 1000 + 2, u64::MAX]
            {
                match Paging::new(page, size) {
                    Err(Error::Invalid(message)) => assert!(message.contains(&page.to_string()), "{message}"),
                    other => panic!("page {page} of {size}: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn a_page_carries_the_numbers_that_were_used() {
        let page = Paging::new(0, 2000).unwrap().page_of(7, vec!["a"]);
        assert_eq!((page.page, page.page_size, page.total, page.records), (1, 1000, 7, vec!["a"]));
    }
}

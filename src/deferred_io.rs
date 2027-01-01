//! Shared submission and execution rules for scheduled filesystem requests.
use crate::permissions::Profile;

pub fn handles(number: u32, operation: u32) -> bool {
    matches!(number, 57 | 58 | 78..=81 | 88..=94 | 102)
        || matches!(number, 106..=108) && operation != 0
        || number == 84 && operation == 2
}

// Check again in the owning process context before touching request buffers.
pub fn validate(number: u32, operation: u32, profile: Profile, submitted: u32, current: u32)
    -> Result<(), i32>
{
    if !profile.allows(number, operation) { return Err(-13); }
    if !handles(number, operation) { return Err(-38); }
    if submitted != current { return Err(-116); }
    Ok(())
}

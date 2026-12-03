#[must_use]
pub const fn scripted(value: u8) -> u8 {
    value
}

#[cfg(test)]
mod tests {
    #[test]
    fn scripted_returns_its_input() {
        assert_eq!(super::scripted(3), 3);
    }
}

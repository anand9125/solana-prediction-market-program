use anchor_lang::prelude::*;

#[error_code]
pub enum ErrorCode {
    #[msg("Vault balance cannot be zero.")]
    InvalidVault,
    #[msg("Invalid market")]
    InvalidMarket,
    #[msg("Invalid settlement deadline")]
    InvalidSettlementDeadline,
    #[msg("Market already settled")]
    MarketAlreadySettled,
    #[msg("Market has expired")]
    MarketExpired,
    #[msg("Invalid amount")]
    InvalidAmount,
    #[msg("Math overflow")]
    MathOverflow,
    #[msg("Invalid token account")]
    InvalidTokenAccount,
    #[msg("Invalid admin")]
    InvalidMarketAuthority,
    #[msg("Market is not settled")]
    MarketNotSettled,
    #[msg("Invalid buyer")]
    InvalidBuyer,
    #[msg("Invalid seller")]
    InvalidSeller,
    #[msg("Invalid trade side")]
    InvalidTradeSide,
    #[msg("buyer does not have enough balance")]
    BuyerInsufficientBalance,
    #[msg("Invalid expiration timestamp")]
    InvalidExpirationTimestamp,
}

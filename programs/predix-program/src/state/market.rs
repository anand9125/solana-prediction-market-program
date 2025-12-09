use anchor_lang::prelude::*;

#[derive(Clone, Copy, AnchorDeserialize, AnchorSerialize, InitSpace, PartialEq)]
pub enum MarketOutcome {
    Yes = 0,
    No = 1,
    Undecided = 2,
}

#[account]
#[derive(InitSpace)]
pub struct Market {
    pub authority: Pubkey,
    #[max_len(256)]
    pub metadata_url: String,
    pub collateral_vault: Pubkey,
    pub collateral_mint: Pubkey,
    pub yes_mint: Pubkey,
    pub no_mint: Pubkey,
    pub market_id: u64,
    pub yes_total: u64,
    pub no_total: u64,
    pub outcome: MarketOutcome,
    pub expiration_timestamp: i64,
    pub is_settled: bool,
    pub bump: u8,
}

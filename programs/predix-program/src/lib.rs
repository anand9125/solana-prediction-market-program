use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Mint, Token, TokenAccount},
};

mod error;
mod state;

use state::*;

declare_id!("2FoSgViaZXUXL8txXYxc893cUSpPCuvdVZBJ9YDzUKzE");

#[program]
pub mod predix_program {
    use std::cmp;

    use anchor_lang::prelude::program_option::COption;
    use anchor_spl::token::{Burn, CloseAccount, MintTo, Transfer};

    use super::*;

    pub fn initialize_market(
        ctx: Context<InitializeMarket>,
        market_id: u64,
        metadata: String,
        expiration_timestamp: i64,
    ) -> Result<()> {
        let market = &mut ctx.accounts.market;
        require!(
            expiration_timestamp > Clock::get()?.unix_timestamp,
            ErrorCode::InvalidExpirationTimestamp
        );
        market.authority = ctx.accounts.admin.key();
        market.metadata_url = metadata;
        market.collateral_vault = ctx.accounts.vault.key();
        market.collateral_mint = ctx.accounts.collateral_mint.key();
        market.yes_mint = ctx.accounts.yes_mint.key();
        market.no_mint = ctx.accounts.no_mint.key();
        market.market_id = market_id;
        market.yes_total = 0;
        market.no_total = 0;
        market.expiration_timestamp = expiration_timestamp;
        market.bump = ctx.bumps.market;
        market.outcome = MarketOutcome::Undecided;
        market.is_settled = false;

        emit!(MarketInitialized {
            market_id,
            market_pda: market.key(),
            authority: market.authority,
            collateral_mint: market.collateral_mint,
            collateral_vault: market.collateral_vault,
            metadata_url: market.metadata_url.clone(),
            yes_mint: market.yes_mint,
            no_mint: market.no_mint,
            expiration_timestamp,
        });

        Ok(())
    }

    pub fn execute_match_multi<'a, 'b, 'c, 'info>(
        ctx: Context<'a, 'b, 'c, 'info, ExecuteMatch<'info>>,
        fills: Vec<MatchFill>,
    ) -> Result<()>
    where
        'c: 'info,
    {
        let market = &ctx.accounts.market;

        require!(!market.is_settled, ErrorCode::MarketAlreadySettled);
        require!(
            Clock::get()?.unix_timestamp < market.expiration_timestamp,
            ErrorCode::MarketExpired
        );
        msg!("Processing {} fills", fills.len());
        require!(!fills.is_empty(), ErrorCode::InvalidAccounts);

        let market_id = market.market_id.to_le_bytes();
        let seed = &[b"market", market_id.as_ref(), &[market.bump]];
        let signer = &[&seed[..]];

        let expected = fills.len().checked_mul(6).ok_or(ErrorCode::MathOverflow)?;
        require!(
            ctx.remaining_accounts.len() == expected,
            ErrorCode::InvalidAccounts
        );

        let mut idx: usize = 0;
        let mut seller_owner: Option<&AccountInfo> = None;
        let mut buyer_owner: Option<&AccountInfo> = None;
        for fill in fills.iter() {
            let buyer_collateral_info = &ctx.remaining_accounts[idx];
            idx += 1;
            let seller_collateral_info = &ctx.remaining_accounts[idx];
            idx += 1;
            let buyer_outcome_info = &ctx.remaining_accounts[idx];
            idx += 1;
            let seller_outcome_info = &ctx.remaining_accounts[idx];
            idx += 1;
            buyer_owner = Some(&ctx.remaining_accounts[idx]);
            idx += 1;
            seller_owner = Some(&ctx.remaining_accounts[idx]);
            idx += 1;

            let buyer_collateral: Account<TokenAccount> = Account::try_from(buyer_collateral_info)?;
            let seller_collateral: Account<TokenAccount> =
                Account::try_from(seller_collateral_info)?;
            let buyer_ata: Account<TokenAccount> = Account::try_from(buyer_outcome_info)?;
            let seller_ata: Account<TokenAccount> = Account::try_from(seller_outcome_info)?;

            require!(fill.price > 0 && fill.shares > 0, ErrorCode::InvalidAmount);

            require!(
                buyer_collateral.mint == market.collateral_mint,
                ErrorCode::InvalidCollateralAccount
            );
            require!(
                seller_collateral.mint == market.collateral_mint,
                ErrorCode::InvalidCollateralAccount
            );

            require!(
                buyer_collateral.owner == buyer_owner.unwrap().key(),
                ErrorCode::InvalidOwner
            );
            require!(
                buyer_ata.owner == buyer_owner.unwrap().key(),
                ErrorCode::InvalidOwner
            );
            require!(
                seller_collateral.owner == seller_owner.unwrap().key(),
                ErrorCode::InvalidOwner
            );
            require!(
                seller_ata.owner == seller_owner.unwrap().key(),
                ErrorCode::InvalidOwner
            );

            match fill.side {
                TradeSide::Yes => {
                    require!(
                        buyer_ata.mint == market.yes_mint,
                        ErrorCode::InvalidTokenAccount
                    );
                    require!(
                        seller_ata.mint == market.yes_mint,
                        ErrorCode::InvalidTokenAccount
                    );
                }
                TradeSide::No => {
                    require!(
                        buyer_ata.mint == market.no_mint,
                        ErrorCode::InvalidTokenAccount
                    );
                    require!(
                        seller_ata.mint == market.no_mint,
                        ErrorCode::InvalidTokenAccount
                    );
                }
            }

            match seller_ata.delegate {
                COption::Some(d) => require!(d == market.key(), ErrorCode::InvalidTokenAccount),
                COption::None => return err!(ErrorCode::InvalidTokenAccount),
            }
            require!(
                seller_ata.delegated_amount >= fill.shares,
                ErrorCode::InvalidDelegate
            );

            match buyer_collateral.delegate {
                COption::Some(d) => require!(d == market.key(), ErrorCode::InvalidTokenAccount),
                COption::None => return err!(ErrorCode::InvalidTokenAccount),
            }

            require!(
                buyer_collateral.delegated_amount >= fill.price,
                ErrorCode::InvalidDelegate
            );

            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    Transfer {
                        from: buyer_collateral.to_account_info().clone(),
                        to: seller_collateral.to_account_info().clone(),
                        authority: ctx.accounts.market.to_account_info().clone(),
                    },
                    signer,
                ),
                fill.price,
            )?;

            token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    Transfer {
                        from: seller_ata.to_account_info().clone(),
                        to: buyer_ata.to_account_info().clone(),
                        authority: ctx.accounts.market.to_account_info().clone(),
                    },
                    signer,
                ),
                fill.shares,
            )?;
        }
        emit!(MatchExecuted {
            market_id: market.market_id,
            market_pda: market.key(),
            admin: ctx.accounts.admin.key(),
            buyer: buyer_owner.unwrap().key(),
            seller: seller_owner.unwrap().key(),
            fills_executed: fills,
        });

        Ok(())
    }

    pub fn split_token(ctx: Context<SplitToken>, market_id: u64, amount: u64) -> Result<()> {
        let market = &mut ctx.accounts.market;
        require!(!market.is_settled, ErrorCode::MarketAlreadySettled);
        require!(market.market_id == market_id, ErrorCode::InvalidMarket);
        require!(
            Clock::get()?.unix_timestamp < market.expiration_timestamp,
            ErrorCode::MarketExpired
        );
        require!(amount > 0, ErrorCode::InvalidAmount);

        token::transfer(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.user_collateral.to_account_info(),
                    to: ctx.accounts.collateral_vault.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            amount,
        )?;

        let market_id = market.market_id.to_le_bytes();
        let seed = &[b"market", market_id.as_ref(), &[market.bump]];
        let signer = &[&seed[..]];

        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.yes_mint.to_account_info(),
                    to: ctx.accounts.yes_ata.to_account_info(),
                    authority: market.to_account_info(),
                },
                signer,
            ),
            amount,
        )?;

        token::mint_to(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                MintTo {
                    mint: ctx.accounts.no_mint.to_account_info(),
                    to: ctx.accounts.no_ata.to_account_info(),
                    authority: market.to_account_info(),
                },
                signer,
            ),
            amount,
        )?;

        market.yes_total = market
            .yes_total
            .checked_add(amount)
            .ok_or(ErrorCode::MathOverflow)?;
        market.no_total = market
            .no_total
            .checked_add(amount)
            .ok_or(ErrorCode::MathOverflow)?;

        emit!(TokensSplit {
            market_id: market.market_id,
            market_pda: market.key(),
            user: ctx.accounts.user.key(),
            amount,
        });
        Ok(())
    }
    pub fn merge_tokens(ctx: Context<MergeToken>, market_id: u64, amount: u64) -> Result<()> {
        let market = &mut ctx.accounts.market;
        require!(!market.is_settled, ErrorCode::MarketAlreadySettled);
        require!(
            Clock::get()?.unix_timestamp < market.expiration_timestamp,
            ErrorCode::MarketExpired
        );
        let min_amount = cmp::min(
            ctx.accounts.yes_ata.amount,
            cmp::min(ctx.accounts.no_ata.amount, amount),
        );
        let market_id = market_id.to_le_bytes();
        let seed = &[b"market", market_id.as_ref(), &[market.bump]];
        let signer = &[&seed[..]];

        token::burn(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Burn {
                    mint: ctx.accounts.yes_mint.to_account_info(),
                    from: ctx.accounts.yes_ata.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            min_amount,
        )?;
        token::burn(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                Burn {
                    mint: ctx.accounts.no_mint.to_account_info(),
                    from: ctx.accounts.no_ata.to_account_info(),
                    authority: ctx.accounts.user.to_account_info(),
                },
            ),
            min_amount,
        )?;

        token::transfer(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.collateral_vault.to_account_info(),
                    to: ctx.accounts.user_collateral.to_account_info(),
                    authority: market.to_account_info(),
                },
                signer,
            ),
            min_amount,
        )?;

        market.yes_total = market
            .yes_total
            .checked_sub(min_amount)
            .ok_or(ErrorCode::MathOverflow)?;
        market.no_total = market
            .no_total
            .checked_sub(min_amount)
            .ok_or(ErrorCode::MathOverflow)?;

        emit!(TokensMerged {
            market_id: market.market_id,
            market_pda: market.key(),
            user: ctx.accounts.user.key(),
            amount: min_amount,
        });
        Ok(())
    }
    pub fn set_winner(
        ctx: Context<SetWinner>,
        is_settled: bool,
        outcome: MarketOutcome,
    ) -> Result<()> {
        require!(
            !ctx.accounts.market.is_settled,
            ErrorCode::MarketAlreadySettled
        );
        let market = &mut ctx.accounts.market;
        market.is_settled = is_settled;
        market.outcome = outcome;

        emit!(MarketSettled {
            market_id: market.market_id,
            market_pda: market.key(),
            outcome,
        });
        Ok(())
    }

    pub fn claim_reward(ctx: Context<ClaimRewards>, market_id: u64) -> Result<()> {
        let market = &mut ctx.accounts.market;

        require!(market.is_settled, ErrorCode::MarketNotSettled);
        require!(market.market_id == market_id, ErrorCode::InvalidMarket);
        // must provide at least one of the outcome ATA
        require!(
            ctx.accounts.yes_ata.is_some() || ctx.accounts.no_ata.is_some(),
            ErrorCode::InvalidTokenAccount
        );

        let market_id = market.market_id.to_le_bytes();
        let seed = &[b"market", market_id.as_ref(), &[market.bump]];
        let signer = &[&seed[..]];

        let yes_amt: u64 = ctx.accounts.yes_ata.as_ref().map(|a| a.amount).unwrap_or(0);
        let no_amt: u64 = ctx.accounts.no_ata.as_ref().map(|a| a.amount).unwrap_or(0);

        if let Some(yes_ata) = ctx.accounts.yes_ata.as_ref() {
            if yes_amt > 0 {
                anchor_spl::token::burn(
                    CpiContext::new(
                        ctx.accounts.token_program.to_account_info(),
                        anchor_spl::token::Burn {
                            mint: ctx.accounts.yes_mint.to_account_info(),
                            from: yes_ata.to_account_info(),
                            authority: ctx.accounts.user.to_account_info(), // user owns ATA
                        },
                    ),
                    yes_amt,
                )?;
            }
            if yes_amt == 0 {
                token::close_account(CpiContext::new(
                    ctx.accounts.token_program.to_account_info(),
                    CloseAccount {
                        account: yes_ata.to_account_info(),
                        destination: ctx.accounts.user.to_account_info(), // gets rent back
                        authority: ctx.accounts.user.to_account_info(),   // user owns the ATA
                    },
                ))?;
            }
        }

        if let Some(no_ata) = ctx.accounts.no_ata.as_ref() {
            if no_amt > 0 {
                anchor_spl::token::burn(
                    CpiContext::new(
                        ctx.accounts.token_program.to_account_info(),
                        anchor_spl::token::Burn {
                            mint: ctx.accounts.no_mint.to_account_info(),
                            from: no_ata.to_account_info(),
                            authority: ctx.accounts.user.to_account_info(),
                        },
                    ),
                    no_amt,
                )?;
            }
            if no_amt == 0 {
                token::close_account(CpiContext::new(
                    ctx.accounts.token_program.to_account_info(),
                    CloseAccount {
                        account: no_ata.to_account_info(),
                        destination: ctx.accounts.user.to_account_info(),
                        authority: ctx.accounts.user.to_account_info(),
                    },
                ))?;
            }
        }

        // payout only for the winning side (0 if missing)
        let pay_amt = match market.outcome {
            MarketOutcome::Yes => yes_amt,
            MarketOutcome::No => no_amt,
            MarketOutcome::Undecided => 0,
        };

        if pay_amt > 0 {
            anchor_spl::token::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.token_program.to_account_info(),
                    anchor_spl::token::Transfer {
                        from: ctx.accounts.collateral_vault.to_account_info(),
                        to: ctx.accounts.user_collateral.to_account_info(),
                        authority: market.to_account_info(),
                    },
                    signer,
                ),
                pay_amt,
            )?;
        }

        market.yes_total = market
            .yes_total
            .checked_sub(yes_amt)
            .ok_or(ErrorCode::MathOverflow)?;
        market.no_total = market
            .no_total
            .checked_sub(no_amt)
            .ok_or(ErrorCode::MathOverflow)?;

        emit!(RewardsClaimed {
            market_id: market.market_id,
            market_pda: market.key(),
            user: ctx.accounts.user.key(),
            amount: pay_amt,
        });
        Ok(())
    }
}

#[derive(Accounts)]
#[instruction(market_id: u64)]
pub struct InitializeMarket<'info> {
    #[account(init, payer = admin, space = 8 + Market::INIT_SPACE, seeds = [b"market", market_id.to_le_bytes().as_ref()], bump)]
    pub market: Account<'info, Market>,

    #[account(init, payer = admin, token::mint = collateral_mint, token::authority = market, seeds = [b"collateral_vault", market_id.to_le_bytes().as_ref()], bump)]
    pub vault: Account<'info, TokenAccount>,

    pub collateral_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = admin,
        mint::decimals = 6,
        mint::authority = market,
        seeds = [b"yes_mint", market_id.to_le_bytes().as_ref()],
        bump
    )]
    pub yes_mint: Account<'info, Mint>,

    #[account(
        init,
        payer = admin,
        mint::decimals = 6,
        mint::authority = market,
        seeds = [b"no_mint", market_id.to_le_bytes().as_ref()],
        bump
    )]
    pub no_mint: Account<'info, Mint>,

    #[account(mut)]
    pub admin: Signer<'info>,

    pub system_program: Program<'info, System>,
    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
}

#[derive(Accounts)]
pub struct ExecuteMatch<'info> {
    #[account(mut, seeds = [b"market", market.market_id.to_le_bytes().as_ref()], bump = market.bump )]
    pub market: Account<'info, Market>,

    #[account(mut)]
    pub admin: Signer<'info>,

    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
#[instruction(market_id: u64)]
pub struct SplitToken<'info> {
    #[account(mut, seeds = [b"market", market_id.to_le_bytes().as_ref()], bump)]
    pub market: Account<'info, Market>,

    #[account(
        mut,
        constraint = user_collateral.mint == market.collateral_mint,
        constraint = user_collateral.owner == user.key()
    )]
    pub user_collateral: Account<'info, TokenAccount>,

    #[account(
        mut,
        constraint = collateral_vault.key() == market.collateral_vault
    )]
    pub collateral_vault: Account<'info, TokenAccount>,

    #[account(
        mut,
        constraint = yes_mint.key() == market.yes_mint
    )]
    pub yes_mint: Account<'info, Mint>,

    #[account(
        mut,
        constraint = no_mint.key() == market.no_mint
    )]
    pub no_mint: Account<'info, Mint>,

    #[account(
        init_if_needed,
        payer = admin,
        associated_token::mint = yes_mint,
        associated_token::authority = user,
    )]
    pub yes_ata: Account<'info, TokenAccount>,

    #[account(
        init_if_needed,
        payer = admin,
        associated_token::mint = no_mint,
        associated_token::authority = user,
    )]
    pub no_ata: Account<'info, TokenAccount>,

    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub admin: Signer<'info>,

    pub token_program: Program<'info, Token>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct MergeToken<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub market: Account<'info, Market>,

    #[account(
        mut,
        constraint = collateral_vault.key() == market.collateral_vault
    )]
    pub collateral_vault: Account<'info, TokenAccount>,

    #[account(
        mut,
        constraint = user_collateral.mint == market.collateral_mint,
        constraint = user_collateral.owner == user.key()
    )]
    pub user_collateral: Account<'info, TokenAccount>,

    #[account(
        mut,
        constraint = yes_mint.key() == market.yes_mint
    )]
    pub yes_mint: Account<'info, Mint>,

    #[account(
        mut,
        constraint = no_mint.key() == market.no_mint
    )]
    pub no_mint: Account<'info, Mint>,

    #[account(mut, constraint = yes_ata.mint == market.yes_mint @ErrorCode::InvalidTokenAccount, constraint = yes_ata.owner == user.key() @ErrorCode::InvalidTokenAccount)]
    pub yes_ata: Account<'info, TokenAccount>,

    #[account(mut, constraint = no_ata.mint == market.no_mint @ErrorCode::InvalidTokenAccount, constraint = no_ata.owner == user.key() @ErrorCode::InvalidTokenAccount)]
    pub no_ata: Account<'info, TokenAccount>,

    pub system_program: Program<'info, System>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
#[instruction(outcome: MarketOutcome)]
pub struct SetWinner<'info> {
    #[account(mut, constraint = market.authority == admin.key() @ErrorCode::InvalidMarketAuthority)]
    pub market: Account<'info, Market>,

    #[account(mut, constraint = market.authority == admin.key() @ErrorCode::InvalidMarketAuthority)]
    pub admin: Signer<'info>,
}

#[derive(Accounts)]
pub struct ClaimRewards<'info> {
    #[account(mut)]
    pub user: Signer<'info>,

    #[account(mut)]
    pub market: Account<'info, Market>,

    #[account(
        mut,
        constraint = collateral_vault.key() == market.collateral_vault
    )]
    pub collateral_vault: Account<'info, TokenAccount>,

    #[account(
        mut,
        constraint = user_collateral.mint == market.collateral_mint,
        constraint = user_collateral.owner == user.key()
    )]
    pub user_collateral: Account<'info, TokenAccount>,

    #[account(
        mut,
        constraint = yes_mint.key() == market.yes_mint
    )]
    pub yes_mint: Account<'info, Mint>,

    #[account(
        mut,
        constraint = no_mint.key() == market.no_mint
    )]
    pub no_mint: Account<'info, Mint>,

    #[account(mut, constraint = yes_ata.mint == market.yes_mint @ErrorCode::InvalidTokenAccount, constraint = yes_ata.owner == user.key() @ErrorCode::InvalidTokenAccount)]
    pub yes_ata: Option<Account<'info, TokenAccount>>,

    #[account(mut, constraint = no_ata.mint == market.no_mint @ErrorCode::InvalidTokenAccount, constraint = no_ata.owner == user.key() @ErrorCode::InvalidTokenAccount)]
    pub no_ata: Option<Account<'info, TokenAccount>>,

    pub system_program: Program<'info, System>,
    pub token_program: Program<'info, Token>,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, PartialEq, Eq, Debug)]
pub enum TradeSide {
    Yes = 0,
    No = 1,
}

#[derive(AnchorDeserialize, AnchorSerialize)]
pub struct MatchFill {
    shares: u64,
    price: u64,
    side: TradeSide,
}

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
    #[msg("Invalid collateral account")]
    InvalidCollateralAccount,
    #[msg("Invalid owner")]
    InvalidOwner,
    #[msg("Invalid accounts")]
    InvalidAccounts,
    #[msg("Invalid delegate")]
    InvalidDelegate,
}

#[event]
pub struct MarketInitialized {
    pub market_id: u64,
    pub market_pda: Pubkey,
    pub authority: Pubkey,
    pub collateral_mint: Pubkey,
    pub collateral_vault: Pubkey,
    pub metadata_url: String,
    pub yes_mint: Pubkey,
    pub no_mint: Pubkey,
    pub expiration_timestamp: i64,
}

#[event]
pub struct MarketSettled {
    pub market_id: u64,
    pub market_pda: Pubkey,
    pub outcome: MarketOutcome,
}
#[event]
pub struct RewardsClaimed {
    pub market_id: u64,
    pub market_pda: Pubkey,
    pub user: Pubkey,
    pub amount: u64,
}
#[event]
pub struct TokensMerged {
    pub market_id: u64,
    pub market_pda: Pubkey,
    pub user: Pubkey,
    pub amount: u64,
}
#[event]
pub struct TokensSplit {
    pub market_id: u64,
    pub market_pda: Pubkey,
    pub user: Pubkey,
    pub amount: u64,
}
#[event]
pub struct MatchExecuted {
    pub market_id: u64,
    pub market_pda: Pubkey,
    pub admin: Pubkey,
    pub buyer: Pubkey,
    pub seller: Pubkey,
    pub fills_executed: Vec<MatchFill>,
}

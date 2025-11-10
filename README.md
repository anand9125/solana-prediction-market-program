# Predix Program

A Solana smart contract that lets users buy and trade YES/NO outcome tokens for a prediction market, then redeem winnings when the market settles.

## ✅ Features

- Create a **market**
  - Stores metadata, expiration timestamp, and authority
  - Creates PDAs:
    - **Collateral Vault** (SPL Token account)
    - **YES Mint**
    - **NO Mint**
- **Split** collateral into YES & NO tokens  
  `1 collateral → 1 YES + 1 NO`
- **Merge** YES & NO tokens back into collateral
- **Execute trades** between users
- **Settle** market with final outcome (`Yes` / `No`)
- **Claim rewards**
  - Burns tokens
  - Pays collateral to winning token holders

---

## Instructions

| Instruction | Purpose |
|-------------|---------|
| `initialize_market` | Create market, vault, YES/NO mints |
| `split_token` | Convert collateral → YES + NO |
| `merge_tokens` | Convert YES + NO → collateral |
| `execute_match_multi` | Transfer tokens & collateral between traders |
| `set_winner` | Mark final outcome |
| `claim_reward` | Burn user tokens and payout winnings |

---

## Account Structure (Simplified)

- **Market PDA**
  - authority
  - metadata (url)
  - collateral_mint
  - yes_mint
  - no_mint
  - vault
  - yes_total / no_total
  - expiration
  - outcome
  - is_settled
  - bump
- **Collateral Vault (PDA)** – holds locked collateral
- **YES / NO Mints (PDA)** – minted only by the market PDA
- **Users**
  - Collateral ATA
  - YES ATA *(optional)*
  - NO ATA *(optional)*

---

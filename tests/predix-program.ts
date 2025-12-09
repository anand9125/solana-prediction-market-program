import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { PredixProgram } from "../target/types/predix_program";
import { BN } from "bn.js";
import { PublicKey } from "@solana/web3.js";
import {
  approve,
  createAccount,
  createMint,
  getAssociatedTokenAddress,
  getOrCreateAssociatedTokenAccount,
  mintTo,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import { expect } from "chai";
import {
  getMatchFills,
  getRemainingAccounts,
  type MatchFill,
} from "./util/executeMatch";

describe("Predix Program", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);
  const program = anchor.workspace.predixProgram as Program<PredixProgram>;

  const admin = anchor.web3.Keypair.generate();
  const user2 = anchor.web3.Keypair.generate();
  const user = anchor.web3.Keypair.generate();
  const marketId = new anchor.BN(1);

  let collateralMint: PublicKey;
  let yesMint: PublicKey;
  let noMint: PublicKey;
  let vaultPDA: PublicKey;
  let marketPDA: PublicKey;

  before(async () => {
    // Airdrop some SOL to test accounts
    await provider.connection.requestAirdrop(
      admin.publicKey,
      10 * anchor.web3.LAMPORTS_PER_SOL
    );
    await provider.connection.requestAirdrop(
      user.publicKey,
      5 * anchor.web3.LAMPORTS_PER_SOL
    );
    await provider.connection.requestAirdrop(
      user2.publicKey,
      5 * anchor.web3.LAMPORTS_PER_SOL
    );

    // wait for airdrop confirmation
    await new Promise((resolve) => setTimeout(resolve, 2000));

    collateralMint = await createMint(
      provider.connection,
      admin,
      admin.publicKey,
      null,
      6
    );

    let [marketPda, marketBump] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("market"), marketId.toArrayLike(Buffer, "le", 8)],
      program.programId
    );
    marketPDA = marketPda;

    let [vaultPda, vaultBump] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("collateral_vault"), marketId.toArrayLike(Buffer, "le", 8)],
      program.programId
    );

    let [yPda, yBump] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("yes_mint"), marketId.toArrayLike(Buffer, "le", 8)],
      program.programId
    );

    let [nPda, nBump] = anchor.web3.PublicKey.findProgramAddressSync(
      [Buffer.from("no_mint"), marketId.toArrayLike(Buffer, "le", 8)],
      program.programId
    );

    yesMint = yPda;
    noMint = nPda;
    vaultPDA = vaultPda;
  });
  describe("Initialize Market", () => {
    it("should initialize a market successfully and listen to event", async () => {
      const metadataURL = "Some metadata about the market";
      const endTime = new BN(Math.floor(Date.now() / 1000) + 60 * 60 * 24); // 24 hours from now

      let eventReceived: any = null;
      let listener = program.addEventListener("marketInitialized", (event) => {
        eventReceived = event;
      });
      const tx = await program.methods
        .initializeMarket(marketId, metadataURL, endTime)
        .accounts({
          collateralMint: collateralMint,
          admin: admin.publicKey,
        })
        .signers([admin])
        .rpc();

      await new Promise((resolve) => setTimeout(resolve, 2000));
      await program.removeEventListener(listener);

      expect(eventReceived).to.not.be.null;
      expect(eventReceived.marketId.toString()).to.equal(marketId.toString());
      expect(eventReceived.marketPda.toBase58()).to.equal(marketPDA.toBase58());
      expect(eventReceived.authority.toBase58()).to.equal(
        admin.publicKey.toBase58()
      );
      expect(eventReceived.collateralMint.toBase58()).to.equal(
        collateralMint.toBase58()
      );
      expect(eventReceived.collateralVault.toBase58()).to.equal(
        vaultPDA.toBase58()
      );
      expect(eventReceived.metadataUrl).to.equal(metadataURL);
      expect(eventReceived.yesMint.toBase58()).to.equal(yesMint.toBase58());
      expect(eventReceived.noMint.toBase58()).to.equal(noMint.toBase58());

      expect(eventReceived.expirationTimestamp.toNumber()).to.equal(
        endTime.toNumber()
      );

      const marketAccount = await program.account.market.fetch(marketPDA);
      expect(marketAccount.authority.toBase58()).to.equal(
        admin.publicKey.toBase58()
      );
      expect(marketAccount.metadataUrl).to.equal(metadataURL);
      expect(marketAccount.collateralVault.toBase58()).to.equal(
        vaultPDA.toBase58()
      );
      expect(marketAccount.collateralMint.toBase58()).to.equal(
        collateralMint.toBase58()
      );
      expect(marketAccount.yesMint.toBase58()).to.equal(yesMint.toBase58());
      expect(marketAccount.noMint.toBase58()).to.equal(noMint.toBase58());
      expect(marketAccount.expirationTimestamp.toNumber()).to.equal(
        endTime.toNumber()
      );
      expect(marketAccount.isSettled).to.equal(false);
    });

    it("should fail to initialize a market with past expiration", async () => {
      const metadataURL = "Some metadata about the market";
      const pastTime = new BN(Math.floor(Date.now() / 1000) - 60 * 60); // 1 hour ago
      try {
        const tx = await program.methods
          .initializeMarket(marketId.add(new BN(1)), metadataURL, pastTime)
          .accounts({
            collateralMint: collateralMint,
            admin: admin.publicKey,
          })
          .signers([admin])
          .rpc();
        expect.fail("The transaction should have failed");
      } catch (err) {
        expect(err.error.errorCode.code).to.equal("InvalidExpirationTimestamp");
      }
    });
  });

  describe("Split Token", async () => {
    it("should split collateral into yes and no tokens", async () => {
      try {
        const amount = new BN(2000000); // 1 token with 6 decimals
        const userCollateral = await createAccount(
          provider.connection,
          user,
          collateralMint,
          user.publicKey
        );

        await mintTo(
          provider.connection,
          admin,
          collateralMint,
          userCollateral,
          admin.publicKey,
          3000000
        );
        const balance = await provider.connection.getTokenAccountBalance(
          userCollateral
        );

        expect(balance.value.uiAmount).to.equal(3);

        const userYesAta = await getAssociatedTokenAddress(
          yesMint,
          user.publicKey
        );

        const userNoAta = await getAssociatedTokenAddress(
          noMint,
          user.publicKey
        );
        // approve the program to spend user's collateral tokens
        await approve(
          provider.connection,
          user,
          userCollateral,
          marketPDA,
          user.publicKey,
          amount.toNumber()
        );

        let eventReceived: any = null;
        let listener = program.addEventListener("tokensSplit", (event) => {
          eventReceived = event;
        });
        await program.methods
          .splitToken(marketId, amount)
          .accounts({
            collateralVault: vaultPDA,
            userCollateral: userCollateral,
            user: user.publicKey,
            admin: admin.publicKey,
            noMint: noMint,
            yesMint: yesMint,
          })
          .signers([user, admin])
          .rpc();
        await new Promise((resolve) => setTimeout(resolve, 2000));
        await program.removeEventListener(listener);

        expect(eventReceived).to.not.be.null;
        expect(eventReceived.marketId.toString()).to.equal(marketId.toString());
        expect(eventReceived.market.toBase58()).to.equal(marketPDA.toBase58());
        expect(eventReceived.user.toBase58()).to.equal(
          user.publicKey.toBase58()
        );
        expect(eventReceived.amount.toNumber()).to.equal(amount.toNumber());

        const market = await program.account.market.fetch(marketPDA);
        const yesBalance = await provider.connection.getTokenAccountBalance(
          userYesAta
        );
        const noBalance = await provider.connection.getTokenAccountBalance(
          userNoAta
        );
        const vaultBalance = await provider.connection.getTokenAccountBalance(
          vaultPDA
        );

        expect(market.yesTotal.toNumber()).to.equal(amount.toNumber());
        expect(market.noTotal.toNumber()).to.equal(amount.toNumber());

        expect(yesBalance.value.uiAmount).to.equal(2);
        expect(noBalance.value.uiAmount).to.equal(2);
        expect(vaultBalance.value.uiAmount).to.equal(2);
      } catch (error) {
        console.error("Error during splitToken test:", error);
      }
    });
    it("should fail with invalid amount", async () => {
      try {
        const amount = new BN(0); // Invalid amount

        const userCollateral = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user,
          collateralMint,
          user.publicKey
        );
        const userYesAta = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user,
          yesMint,
          user.publicKey
        );

        const userNoAta = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user,
          noMint,
          user.publicKey
        );
        await program.methods
          .splitToken(marketId, amount)
          .accounts({
            collateralVault: vaultPDA,
            userCollateral: userCollateral.address,
            user: user.publicKey,
            noMint: noMint,
            yesMint: yesMint,
          })
          .signers([user])
          .rpc();
        expect.fail("The transaction should have failed");
      } catch (error) {
        expect(error.error.errorCode.code).to.equal("InvalidAmount");
      }
    });
  });

  describe("Merge Token", () => {
    it("should merge yes and no tokens back into collateral", async () => {
      const amount = new BN(1000000); // 1 token with 6 decimals

      const userCollateral = await getOrCreateAssociatedTokenAccount(
        provider.connection,
        user,
        collateralMint,
        user.publicKey
      );
      const userYesAta = await getOrCreateAssociatedTokenAccount(
        provider.connection,
        user,
        yesMint,
        user.publicKey
      );

      const userNoAta = await getOrCreateAssociatedTokenAccount(
        provider.connection,
        user,
        noMint,
        user.publicKey
      );

      let eventReceived: any = null;
      let listener = program.addEventListener("tokensMerged", (event) => {
        eventReceived = event;
      });
      await program.methods
        .mergeTokens(marketId, amount)
        .accounts({
          collateralVault: vaultPDA,
          market: marketPDA,
          noAta: userNoAta.address,
          yesAta: userYesAta.address,
          user: user.publicKey,
          noMint: noMint,
          yesMint: yesMint,
          userCollateral: userCollateral.address,
        })
        .signers([user])
        .rpc();
      await new Promise((resolve) => setTimeout(resolve, 2000));
      await program.removeEventListener(listener);

      expect(eventReceived).to.not.be.null;
      expect(eventReceived.marketId.toString()).to.equal(marketId.toString());
      expect(eventReceived.market.toBase58()).to.equal(marketPDA.toBase58());
      expect(eventReceived.user.toBase58()).to.equal(user.publicKey.toBase58());
      expect(eventReceived.amount.toNumber()).to.equal(amount.toNumber());

      const collateralBalance =
        await provider.connection.getTokenAccountBalance(
          userCollateral.address
        );
      const yesBalance = await provider.connection.getTokenAccountBalance(
        userYesAta.address
      );
      const noBalance = await provider.connection.getTokenAccountBalance(
        userNoAta.address
      );
      const market = await program.account.market.fetch(marketPDA);
      const vaultBalance = await provider.connection.getTokenAccountBalance(
        vaultPDA
      );

      expect(market.yesTotal.toNumber()).to.equal(1000000);
      expect(market.noTotal.toNumber()).to.equal(1000000);
      expect(vaultBalance.value.uiAmount).to.equal(1);
      expect(collateralBalance.value.uiAmount).to.equal(2);
      expect(yesBalance.value.uiAmount).to.equal(1);
      expect(noBalance.value.uiAmount).to.equal(1);
    });
  });

  describe("Execute Match", () => {
    it("should execute a match between two users", async () => {
      try {
        const sellerCollateral = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user,
          collateralMint,
          user.publicKey
        );
        const sellerYesAta = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user,
          yesMint,
          user.publicKey
        );
        const buyerCollateral = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user2,
          collateralMint,
          user2.publicKey
        );
        const buyerYesAta = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user2,
          yesMint,
          user2.publicKey
        );

        await mintTo(
          provider.connection,
          admin,
          collateralMint,
          buyerCollateral.address,
          admin.publicKey,
          1000000
        );
        // approve the program to spend buyer's collateral tokens
        await approve(
          provider.connection,
          user2,
          buyerCollateral.address,
          marketPDA,
          user2.publicKey,
          1000000
        );

        await approve(
          provider.connection,
          user,
          sellerYesAta.address,
          marketPDA,
          user.publicKey,
          1000000
        );
        // 1 yes token for 0.6 + 0.4 price
        const fills: MatchFill[] = getMatchFills(
          [BigInt(500_000), BigInt(500_000)], // 0.5 + 0.5 shares
          [BigInt(600_000), BigInt(400_000)], // 0.6 + 0.4 price
          ["Yes", "Yes"]
        );

        const remainingAcc = getRemainingAccounts(
          [buyerCollateral.address, buyerCollateral.address], // same
          [sellerCollateral.address, sellerCollateral.address], //diff
          [buyerYesAta.address, buyerYesAta.address], // same
          [sellerYesAta.address, sellerYesAta.address], // diff
          [user2.publicKey, user2.publicKey], // buyer owner
          [user.publicKey, user.publicKey]
        );

        let eventReceived: any = null;
        let listener = program.addEventListener("matchExecuted", (event) => {
          eventReceived = event;
        });

        await program.methods
          .executeMatchMulti(fills)
          .accounts({
            market: marketPDA,
            admin: admin.publicKey,
          } as any)
          .remainingAccounts(remainingAcc)
          .signers([admin])
          .rpc();

        await new Promise((resolve) => setTimeout(resolve, 2000));
        await program.removeEventListener(listener);

        expect(eventReceived).to.not.be.null;
        expect(eventReceived.marketId.toString()).to.equal(marketId.toString());
        expect(eventReceived.market.toBase58()).to.equal(marketPDA.toBase58());
        expect(eventReceived.admin.toBase58()).to.equal(
          admin.publicKey.toBase58()
        );
        expect(eventReceived.fillsExecuted.length).to.equal(2);
        expect(eventReceived.fillsExecuted[0].shares.toNumber()).to.equal(500000);
        expect(eventReceived.fillsExecuted[0].price.toNumber()).to.equal(600000);
        expect(eventReceived.fillsExecuted[0].side).to.have.property("yes");
        expect(eventReceived.fillsExecuted[1].shares.toNumber()).to.equal(500000);
        expect(eventReceived.fillsExecuted[1].price.toNumber()).to.equal(400000);
        expect(eventReceived.fillsExecuted[1].side).to.have.property("yes");

        const sellerCollateralBalance =
          await provider.connection.getTokenAccountBalance(
            sellerCollateral.address
          );
        const sellerYesBalance =
          await provider.connection.getTokenAccountBalance(
            sellerYesAta.address
          );

        const buyerYesBalance =
          await provider.connection.getTokenAccountBalance(buyerYesAta.address);
        const buyerCollateralBalance =
          await provider.connection.getTokenAccountBalance(
            buyerCollateral.address
          );

        expect(sellerCollateralBalance.value.uiAmount).to.equal(3);
        expect(sellerYesBalance.value.uiAmount).to.equal(0);
        expect(buyerCollateralBalance.value.uiAmount).to.equal(0);
        expect(buyerYesBalance.value.uiAmount).to.equal(1);
      } catch (error) {
        console.error("Error executing match:", error);
      }
    });
  });

  describe("Settle Market", () => {
    it("should settle the market successfully", async () => {
      const result = true;
      const outcome = { yes: {} };

      let eventReceived: any = null;
      let listener = program.addEventListener("marketSettled", (event) => {
        eventReceived = event;
      });

      await program.methods
        .setWinner(result, outcome)
        .accounts({
          market: marketPDA,
          admin: admin.publicKey,
        })
        .signers([admin])
        .rpc();

      await new Promise((resolve) => setTimeout(resolve, 2000));
      await program.removeEventListener(listener);

      expect(eventReceived).to.not.be.null;
      expect(eventReceived.marketId.toString()).to.equal(marketId.toString());
      expect(eventReceived.marketPda.toBase58()).to.equal(marketPDA.toBase58());
      expect(eventReceived.outcome).to.have.property("yes");
      expect(eventReceived.outcome.yes).to.deep.equal({});

      const marketAccount = await program.account.market.fetch(marketPDA);

      expect(marketAccount.isSettled).to.equal(true);
      expect(marketAccount.outcome).to.have.property("yes");
    });
    it("should fail to settle an already settled market", async () => {
      const result = false;
      const outcome = { no: {} };
      try {
        await program.methods
          .setWinner(result, outcome)
          .accounts({
            market: marketPDA,
            admin: admin.publicKey,
          })
          .signers([admin])
          .rpc();
        expect.fail("The transaction should have failed");
      } catch (err) {
        expect(err.error.errorCode.code).to.equal("MarketAlreadySettled");
      }
    });
  });

  describe("Redeem Winnings", () => {
    it("should redeem winnings for YES token holders", async () => {
      try {
        const userYesAta = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user2,
          yesMint,
          user2.publicKey
        );

        const userCollateral = await getOrCreateAssociatedTokenAccount(
          provider.connection,
          user2,
          collateralMint,
          user2.publicKey
        );

        let eventReceived: any = null;
        let listener = program.addEventListener("rewardsClaimed", (event) => {
          eventReceived = event;
        });

        await program.methods
          .claimReward(marketId)
          .accounts({
            market: marketPDA,
            userCollateral: userCollateral.address,
            collateralVault: vaultPDA,
            yesAta: userYesAta.address,
            user: user2.publicKey,
            yesMint: yesMint,
            noMint: noMint,
            noAta: null,
          })
          .signers([user2])
          .rpc();

        await new Promise((resolve) => setTimeout(resolve, 2000));
        await program.removeEventListener(listener);

        expect(eventReceived).to.not.be.null;
        expect(eventReceived.marketId.toString()).to.equal(marketId.toString());
        expect(eventReceived.market.toBase58()).to.equal(marketPDA.toBase58());
        expect(eventReceived.user.toBase58()).to.equal(
          user2.publicKey.toBase58()
        );
        expect(eventReceived.amount.toNumber()).to.equal(1000000);

        const userYesBalance = await provider.connection.getTokenAccountBalance(
          userYesAta.address
        );
        const userCollateralBalance =
          await provider.connection.getTokenAccountBalance(
            userCollateral.address
          );
        const market = await program.account.market.fetch(marketPDA);
        const vault = await provider.connection.getTokenAccountBalance(
          vaultPDA
        );

        expect(userCollateralBalance.value.uiAmount).to.equal(1);
        expect(userYesBalance.value.uiAmount).to.equal(0);
        expect(market.yesTotal.toNumber()).to.equal(0);
        expect(market.noTotal.toNumber()).to.equal(1000000);
        expect(vault.value.uiAmount).to.equal(0);
      } catch (error) {
        console.error("Error redeeming winnings:", error);
      }
    });
  });
});

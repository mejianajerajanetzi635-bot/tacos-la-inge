// Tacos La Inge - Cliente de prueba en Rust (devnet)
// Se ejecuta en tu computadora:  cargo run -- <PROGRAM_ID> <ruta/a/wallet.json>
use solana_client::rpc_client::RpcClient;
use solana_sdk::{
    commitment_config::CommitmentConfig,
    hash::hash,
    instruction::{AccountMeta, Instruction},
    native_token::LAMPORTS_PER_SOL,
    pubkey::Pubkey,
    signature::{read_keypair_file, Keypair, Signer},
    system_instruction, system_program,
    transaction::Transaction,
};
use std::{error::Error, str::FromStr};

type Resultado<T> = Result<T, Box<dyn Error>>;

const CAJERO: u8 = 1;
const CLIENTE: u8 = 2;

/// Identificador de instruccion de Anchor: primeros 8 bytes de sha256("global:<nombre>").
fn datos(nombre: &str) -> Vec<u8> {
    hash(format!("global:{nombre}").as_bytes()).to_bytes()[..8].to_vec()
}

/// Texto en formato Borsh: longitud (u32) + bytes.
fn texto(buf: &mut Vec<u8>, t: &str) {
    buf.extend_from_slice(&(t.len() as u32).to_le_bytes());
    buf.extend_from_slice(t.as_bytes());
}

/// Envia una transaccion. El primer firmante paga la comision.
fn enviar(rpc: &RpcClient, ix: &[Instruction], firmantes: &[&Keypair]) -> Resultado<String> {
    let bloque = rpc.get_latest_blockhash()?;
    let tx = Transaction::new_signed_with_payer(
        ix,
        Some(&firmantes[0].pubkey()),
        &firmantes.to_vec(),
        bloque,
    );
    Ok(rpc.send_and_confirm_transaction(&tx)?.to_string())
}

fn main() -> Resultado<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        return Err("Uso: cargo run -- <PROGRAM_ID> <ruta/a/wallet.json>".into());
    }
    let programa = Pubkey::from_str(&args[1])?;
    let admin = read_keypair_file(&args[2])?;
    let rpc = RpcClient::new_with_commitment(
        "https://api.devnet.solana.com".to_string(),
        CommitmentConfig::confirmed(),
    );
    let sistema = system_program::id();
    let pda = |semillas: &[&[u8]]| Pubkey::find_program_address(semillas, &programa).0;

    let negocio = pda(&[b"negocio", admin.pubkey().as_ref()]);
    let pda_usuario = |w: &Pubkey| pda(&[b"usuario", negocio.as_ref(), w.as_ref()]);

    // 1. Negocio (solo se crea la primera vez)
    let existe = rpc
        .get_account_with_commitment(&negocio, rpc.commitment())?
        .value
        .is_some();
    if !existe {
        let mut d = datos("inicializar_negocio");
        texto(&mut d, "Tacos La Inge");
        texto(&mut d, "La Inge");
        let ix = Instruction::new_with_bytes(
            programa,
            &d,
            vec![
                AccountMeta::new(negocio, false),
                AccountMeta::new(pda_usuario(&admin.pubkey()), false),
                AccountMeta::new(admin.pubkey(), true),
                AccountMeta::new_readonly(sistema, false),
            ],
        );
        enviar(&rpc, &[ix], &[&admin])?;
        println!("Negocio creado");
    }

    // 2. Usuarios de prueba (wallets nuevas en cada ejecucion)
    let cajero = Keypair::new();
    let cliente = Keypair::new();
    let fondeo = [&cajero, &cliente].map(|u| {
        system_instruction::transfer(&admin.pubkey(), &u.pubkey(), LAMPORTS_PER_SOL / 20)
    });
    enviar(&rpc, &fondeo, &[&admin])?;

    for (wallet, nombre, rol) in [
        (cajero.pubkey(), "Cajero Demo", CAJERO),
        (cliente.pubkey(), "Cliente Demo", CLIENTE),
    ] {
        let mut d = datos("registrar_usuario");
        texto(&mut d, nombre);
        d.push(rol);
        let ix = Instruction::new_with_bytes(
            programa,
            &d,
            vec![
                AccountMeta::new_readonly(negocio, false),
                AccountMeta::new(pda_usuario(&wallet), false),
                AccountMeta::new_readonly(wallet, false),
                AccountMeta::new(admin.pubkey(), true),
                AccountMeta::new_readonly(sistema, false),
            ],
        );
        enviar(&rpc, &[ix], &[&admin])?;
        println!("Usuario {nombre}: {wallet}");
    }

    // 3. El cajero crea una factura (precios en lamports, de prueba)
    // Negocio: 8 id + 32 admin + (4 + n) nombre + 8 total_facturas
    let info = rpc.get_account_data(&negocio)?;
    let n = u32::from_le_bytes(info[40..44].try_into()?) as usize;
    let folio = u64::from_le_bytes(info[44 + n..52 + n].try_into()?);
    let factura = pda(&[b"factura", negocio.as_ref(), &folio.to_le_bytes()]);

    let conceptos: [(&str, u32, u64); 2] = [
        ("Taco al pastor", 5, 200_000),
        ("Agua de horchata", 1, 300_000),
    ];
    let mut d = datos("crear_factura");
    d.extend_from_slice(&(conceptos.len() as u32).to_le_bytes());
    for (descripcion, cantidad, precio) in conceptos {
        texto(&mut d, descripcion);
        d.extend_from_slice(&cantidad.to_le_bytes());
        d.extend_from_slice(&precio.to_le_bytes());
    }
    let ix = Instruction::new_with_bytes(
        programa,
        &d,
        vec![
            AccountMeta::new(negocio, false),
            AccountMeta::new_readonly(pda_usuario(&cajero.pubkey()), false),
            AccountMeta::new_readonly(pda_usuario(&cliente.pubkey()), false),
            AccountMeta::new(factura, false),
            AccountMeta::new(cajero.pubkey(), true),
            AccountMeta::new_readonly(sistema, false),
        ],
    );
    enviar(&rpc, &[ix], &[&cajero])?;
    println!("Factura #{folio} creada");

    // 4. El cliente paga
    let ix = Instruction::new_with_bytes(
        programa,
        &datos("pagar_factura"),
        vec![
            AccountMeta::new_readonly(negocio, false),
            AccountMeta::new(factura, false),
            AccountMeta::new(cliente.pubkey(), true),
            AccountMeta::new(admin.pubkey(), false),
            AccountMeta::new_readonly(sistema, false),
        ],
    );
    let firma = enviar(&rpc, &[ix], &[&cliente])?;

    let total: u64 = conceptos.iter().map(|c| c.1 as u64 * c.2).sum();
    println!("Total pagado (SOL): {}", total as f64 / LAMPORTS_PER_SOL as f64);
    println!("Transaccion: https://explorer.solana.com/tx/{firma}?cluster=devnet");
    Ok(())
}

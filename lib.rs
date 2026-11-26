// Tacos La Inge - Sistema de facturas en Solana (Anchor)
use anchor_lang::prelude::*;
use anchor_lang::system_program::{transfer, Transfer};

// Solana Playground reemplaza este ID automáticamente al hacer "Build".
declare_id!("11111111111111111111111111111111");

pub const MAX_TEXTO: usize = 32; // bytes
pub const MAX_CONCEPTOS: usize = 10;

#[program]
pub mod tacos_la_inge {
    use super::*;

    /// Crea el negocio. Quien firma queda como administrador y recibe los pagos.
    pub fn inicializar_negocio(
        ctx: Context<InicializarNegocio>,
        nombre_negocio: String,
        nombre_admin: String,
    ) -> Result<()> {
        validar_texto(&nombre_negocio)?;
        validar_texto(&nombre_admin)?;

        let negocio_key = ctx.accounts.negocio.key();
        let admin_key = ctx.accounts.admin.key();

        let negocio = &mut ctx.accounts.negocio;
        negocio.admin = admin_key;
        negocio.nombre = nombre_negocio;
        negocio.total_facturas = 0;

        let usuario = &mut ctx.accounts.usuario_admin;
        usuario.negocio = negocio_key;
        usuario.wallet = admin_key;
        usuario.nombre = nombre_admin;
        usuario.rol = Rol::Admin;
        usuario.activo = true;
        Ok(())
    }

    /// El admin da de alta cajeros y clientes.
    pub fn registrar_usuario(
        ctx: Context<RegistrarUsuario>,
        nombre: String,
        rol: Rol,
    ) -> Result<()> {
        validar_texto(&nombre)?;
        require!(rol != Rol::Admin, ErrorFactura::RolNoPermitido);

        let usuario = &mut ctx.accounts.usuario;
        usuario.negocio = ctx.accounts.negocio.key();
        usuario.wallet = ctx.accounts.wallet.key();
        usuario.nombre = nombre;
        usuario.rol = rol;
        usuario.activo = true;
        Ok(())
    }

    /// El admin activa o desactiva un usuario.
    pub fn cambiar_estado_usuario(ctx: Context<CambiarEstadoUsuario>, activo: bool) -> Result<()> {
        require_keys_neq!(
            ctx.accounts.usuario.wallet,
            ctx.accounts.negocio.admin,
            ErrorFactura::RolNoPermitido
        );
        ctx.accounts.usuario.activo = activo;
        Ok(())
    }

    /// Un admin o cajero emite una factura a un cliente. Precios en lamports.
    pub fn crear_factura(ctx: Context<CrearFactura>, conceptos: Vec<Concepto>) -> Result<()> {
        let emisor = &ctx.accounts.usuario_emisor;
        require!(emisor.activo, ErrorFactura::UsuarioInactivo);
        require!(
            emisor.rol == Rol::Admin || emisor.rol == Rol::Cajero,
            ErrorFactura::NoAutorizado
        );

        let cliente = &ctx.accounts.usuario_cliente;
        require!(cliente.activo, ErrorFactura::UsuarioInactivo);
        require!(cliente.rol == Rol::Cliente, ErrorFactura::RolNoPermitido);

        require!(
            !conceptos.is_empty() && conceptos.len() <= MAX_CONCEPTOS,
            ErrorFactura::ConceptosInvalidos
        );

        // El total se calcula dentro del programa para que nadie lo altere.
        let mut total: u64 = 0;
        for c in conceptos.iter() {
            validar_texto(&c.descripcion)?;
            require!(
                c.cantidad > 0 && c.precio_unitario > 0,
                ErrorFactura::ConceptosInvalidos
            );
            let subtotal = c
                .precio_unitario
                .checked_mul(c.cantidad as u64)
                .ok_or(ErrorFactura::Desbordamiento)?;
            total = total
                .checked_add(subtotal)
                .ok_or(ErrorFactura::Desbordamiento)?;
        }

        let negocio_key = ctx.accounts.negocio.key();
        let folio = ctx.accounts.negocio.total_facturas;

        let factura = &mut ctx.accounts.factura;
        factura.negocio = negocio_key;
        factura.folio = folio;
        factura.emisor = ctx.accounts.emisor.key();
        factura.cliente = ctx.accounts.usuario_cliente.wallet;
        factura.conceptos = conceptos;
        factura.total = total;
        factura.estado = Estado::Pendiente;
        factura.creada_en = Clock::get()?.unix_timestamp;
        factura.pagada_en = 0;

        ctx.accounts.negocio.total_facturas = folio
            .checked_add(1)
            .ok_or(ErrorFactura::Desbordamiento)?;
        Ok(())
    }

    /// El cliente paga su factura: transfiere SOL al admin del negocio.
    pub fn pagar_factura(ctx: Context<PagarFactura>) -> Result<()> {
        require!(
            ctx.accounts.factura.estado == Estado::Pendiente,
            ErrorFactura::FacturaNoPendiente
        );

        transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                Transfer {
                    from: ctx.accounts.cliente.to_account_info(),
                    to: ctx.accounts.admin.to_account_info(),
                },
            ),
            ctx.accounts.factura.total,
        )?;

        let factura = &mut ctx.accounts.factura;
        factura.estado = Estado::Pagada;
        factura.pagada_en = Clock::get()?.unix_timestamp;
        Ok(())
    }

    /// El admin, o el cajero que la emitió, cancela una factura pendiente.
    pub fn cancelar_factura(ctx: Context<CancelarFactura>) -> Result<()> {
        let usuario = &ctx.accounts.usuario;
        require!(usuario.activo, ErrorFactura::UsuarioInactivo);
        require!(
            usuario.rol == Rol::Admin || ctx.accounts.factura.emisor == usuario.wallet,
            ErrorFactura::NoAutorizado
        );
        require!(
            ctx.accounts.factura.estado == Estado::Pendiente,
            ErrorFactura::FacturaNoPendiente
        );
        ctx.accounts.factura.estado = Estado::Cancelada;
        Ok(())
    }
}

fn validar_texto(texto: &str) -> Result<()> {
    require!(
        !texto.is_empty() && texto.len() <= MAX_TEXTO,
        ErrorFactura::TextoInvalido
    );
    Ok(())
}

// ---------- Contextos (cuentas de cada transacción) ----------

#[derive(Accounts)]
pub struct InicializarNegocio<'info> {
    #[account(
        init,
        payer = admin,
        space = 8 + Negocio::INIT_SPACE,
        seeds = [b"negocio", admin.key().as_ref()],
        bump
    )]
    pub negocio: Account<'info, Negocio>,
    #[account(
        init,
        payer = admin,
        space = 8 + Usuario::INIT_SPACE,
        seeds = [b"usuario", negocio.key().as_ref(), admin.key().as_ref()],
        bump
    )]
    pub usuario_admin: Account<'info, Usuario>,
    #[account(mut)]
    pub admin: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct RegistrarUsuario<'info> {
    #[account(has_one = admin @ ErrorFactura::NoAutorizado)]
    pub negocio: Account<'info, Negocio>,
    #[account(
        init,
        payer = admin,
        space = 8 + Usuario::INIT_SPACE,
        seeds = [b"usuario", negocio.key().as_ref(), wallet.key().as_ref()],
        bump
    )]
    pub usuario: Account<'info, Usuario>,
    /// CHECK: solo se guarda su llave pública.
    pub wallet: UncheckedAccount<'info>,
    #[account(mut)]
    pub admin: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CambiarEstadoUsuario<'info> {
    #[account(has_one = admin @ ErrorFactura::NoAutorizado)]
    pub negocio: Account<'info, Negocio>,
    #[account(mut, has_one = negocio)]
    pub usuario: Account<'info, Usuario>,
    pub admin: Signer<'info>,
}

#[derive(Accounts)]
pub struct CrearFactura<'info> {
    #[account(mut)]
    pub negocio: Box<Account<'info, Negocio>>,
    #[account(
        seeds = [b"usuario", negocio.key().as_ref(), emisor.key().as_ref()],
        bump
    )]
    pub usuario_emisor: Box<Account<'info, Usuario>>,
    #[account(has_one = negocio)]
    pub usuario_cliente: Box<Account<'info, Usuario>>,
    #[account(
        init,
        payer = emisor,
        space = 8 + Factura::INIT_SPACE,
        seeds = [b"factura", negocio.key().as_ref(), &negocio.total_facturas.to_le_bytes()],
        bump
    )]
    pub factura: Box<Account<'info, Factura>>,
    #[account(mut)]
    pub emisor: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct PagarFactura<'info> {
    #[account(has_one = admin)]
    pub negocio: Account<'info, Negocio>,
    #[account(
        mut,
        has_one = negocio,
        has_one = cliente @ ErrorFactura::NoAutorizado
    )]
    pub factura: Box<Account<'info, Factura>>,
    #[account(mut)]
    pub cliente: Signer<'info>,
    /// Wallet que recibe el pago (validada con has_one en `negocio`).
    #[account(mut)]
    pub admin: SystemAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CancelarFactura<'info> {
    pub negocio: Account<'info, Negocio>,
    #[account(mut, has_one = negocio)]
    pub factura: Box<Account<'info, Factura>>,
    #[account(
        seeds = [b"usuario", negocio.key().as_ref(), firmante.key().as_ref()],
        bump
    )]
    pub usuario: Account<'info, Usuario>,
    pub firmante: Signer<'info>,
}

// ---------- Datos guardados en la blockchain ----------

#[account]
#[derive(InitSpace)]
pub struct Negocio {
    pub admin: Pubkey,
    #[max_len(32)]
    pub nombre: String,
    pub total_facturas: u64,
}

#[account]
#[derive(InitSpace)]
pub struct Usuario {
    pub negocio: Pubkey,
    pub wallet: Pubkey,
    #[max_len(32)]
    pub nombre: String,
    pub rol: Rol,
    pub activo: bool,
}

#[account]
#[derive(InitSpace)]
pub struct Factura {
    pub negocio: Pubkey,
    pub folio: u64,
    pub emisor: Pubkey,
    pub cliente: Pubkey,
    #[max_len(10)]
    pub conceptos: Vec<Concepto>,
    pub total: u64,
    pub estado: Estado,
    pub creada_en: i64,
    pub pagada_en: i64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, InitSpace)]
pub struct Concepto {
    #[max_len(32)]
    pub descripcion: String,
    pub cantidad: u32,
    pub precio_unitario: u64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, InitSpace)]
pub enum Rol {
    Admin,
    Cajero,
    Cliente,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, InitSpace)]
pub enum Estado {
    Pendiente,
    Pagada,
    Cancelada,
}

#[error_code]
pub enum ErrorFactura {
    #[msg("No tienes permiso para esta accion")]
    NoAutorizado,
    #[msg("El usuario esta inactivo")]
    UsuarioInactivo,
    #[msg("Rol no permitido para esta operacion")]
    RolNoPermitido,
    #[msg("El texto debe tener entre 1 y 32 bytes")]
    TextoInvalido,
    #[msg("Conceptos invalidos (1 a 10, con cantidad y precio mayores a 0)")]
    ConceptosInvalidos,
    #[msg("La factura no esta pendiente")]
    FacturaNoPendiente,
    #[msg("Desbordamiento numerico")]
    Desbordamiento,
}

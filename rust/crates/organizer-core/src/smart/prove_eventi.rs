use super::*;
use crate::prova::Prova;
use crate::smart::Disco;

const D3: &str = r"\Device\Harddisk3\DR21";

fn correnti() -> Correnti {
    Correnti {
        dischi: vec![(r"\Device\Harddisk0\DR0".into(), 0), (D3.into(), 3)],
        volumi: vec![(r"\Device\HarddiskVolume3".into(), 0), (r"\Device\HarddiskVolume40".into(), 3)],
        lettere: vec![('C', 0), ('Q', 3)],
    }
}

fn evento(fornitore: &str, id: u32, dati: &str) -> String {
    format!(
        "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{fornitore}'/>\
         <EventID Qualifiers='32772'>{id}</EventID></System><EventData>{dati}</EventData></Event>"
    )
}

fn disk(id: u32, dove: &str) -> String {
    evento("disk", id, &format!("<Data>{dove}</Data><Binary>00</Binary>"))
}

fn ntfs(id: u32, volume: &str, altro: &str) -> String {
    let d = format!(
        "<Data Name='VolumeId'>Q:</Data><Data Name='DeviceName'>{volume}</Data><Data Name='DeviceSerialNumber'>FINTO</Data>{altro}"
    );
    evento("Microsoft-Windows-Ntfs", id, &d)
}

#[test]
fn ogni_evento_va_solo_al_suo_disco() {
    let mut xml = String::new();
    xml += &disk(51, D3).repeat(60);
    // lo stesso numero di disco, ma un apparecchio di prima (DR diverso): non e' di nessuno
    xml += &disk(51, r"\Device\Harddisk3\DR5").repeat(60);
    xml += &disk(7, r"\Device\Harddisk9\DR9").repeat(60);
    xml += &ntfs(140, r"\Device\HarddiskVolume40", "").repeat(4);
    xml += &ntfs(140, r"\Device\HarddiskVolume12", "").repeat(40);
    xml += &ntfs(98, r"\Device\HarddiskVolume3", "<Data Name='CorruptionActionState'>0</Data>").repeat(9);
    xml += &evento("disk", 157, "<Data>3</Data>");
    let conti = analizza_windows(&xml, &correnti());
    assert_eq!(conti.keys().copied().collect::<Vec<_>>(), vec![3]);
    assert_eq!(conti[&3], BTreeMap::from([(Genere::Paginazione, 60), (Genere::Registro, 4)]));
    let rotto = ntfs(98, r"\Device\HarddiskVolume3", "<Data Name='CorruptionActionState'>2</Data>");
    assert_eq!(analizza_windows(&rotto, &correnti())[&0], BTreeMap::from([(Genere::FileSystem, 1)]));
}

#[test]
fn un_evento_solo_non_allarma_e_il_disco_sano_per_smart_va_in_errore() {
    let mut d = Disco { sano: Some(true), errori: Some(0), ..Disco::default() };
    for genere in [Genere::Blocco, Genere::Paginazione, Genere::Controllore, Genere::Ripetuta, Genere::Registro] {
        d.segnali = vec![Segnale { genere, volte: 1 }];
        assert_eq!(d.giudizio().0, Giudizio::Buono, "{genere:?}");
    }
    // qualche tentativo ripetuto, anche tanti, non basta a dirlo rotto
    d.segnali = vec![Segnale { genere: Genere::Ripetuta, volte: 500 }];
    assert_eq!((d.giudizio().0, d.in_errore()), (Giudizio::Attenzione, false));
    d.segnali = vec![Segnale { genere: Genere::Paginazione, volte: 3507 }, Segnale { genere: Genere::Registro, volte: 173 }];
    let (g, motivi) = d.giudizio();
    assert_eq!((g, d.in_errore()), (Giudizio::Pericolo, true));
    assert_eq!(motivi.len(), 2);
    assert!(motivi[0].contains("3507"), "{motivi:?}");
}

#[cfg(windows)]
#[test]
fn gli_errori_visti_da_organizer_restano_sul_disco_di_allora() {
    let p = Prova::nuova();
    p.innesta("smart.correnti", correnti());
    p.innesta("smart.eventi", Some(String::new()));
    assert_eq!(classe(&io::Error::from_raw_os_error(21)), Some(Genere::NonPronto));
    assert_eq!(classe(&io::Error::from_raw_os_error(23)), Some(Genere::Lettura));
    assert_eq!(classe(&io::Error::from_raw_os_error(2)), None);
    assert_eq!(bersaglio_di(Path::new(r"Q:\foto\a.jpg")).as_deref(), Some(D3));
    assert_eq!(bersaglio_di(Path::new(r"\\server\cartella")), None);
    annota(D3, Genere::NonPronto);
    assert_eq!(di_windows()[&3], vec![Segnale { genere: Genere::NonPronto, volte: 1 }]);
    // il disco e' stato staccato e al suo posto ce n'e' un altro
    let mut dopo = correnti();
    dopo.dischi[1].0 = r"\Device\Harddisk3\DR22".into();
    p.innesta("smart.correnti", dopo);
    assert!(di_windows().is_empty());
}

#[test]
fn nel_nucleo_il_nome_riusato_riparte_da_zero() {
    assert_eq!((corto("/dev/sda1"), corto("nvme0n1p2"), corto("/dev/nvme0")), ("sda".into(), "nvme0".into(), "nvme0".into()));
    let righe = "blk_update_request: I/O error, dev sda, sector 8\n\
                 sd 0:0:0:0: [sda] Attached SCSI disk\n\
                 I/O error, dev sda, sector 16 op 0x0\n\
                 critical medium error, dev sda, sector 24\n\
                 Buffer I/O error on dev sdb1, logical block 0\n\
                 usb 1-1: USB disconnect\n";
    assert_eq!(analizza_nucleo(righe), BTreeMap::from([("sda".to_string(), 2), ("sdb".to_string(), 1)]));
}

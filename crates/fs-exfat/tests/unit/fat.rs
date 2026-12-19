use super::*;

#[test]
fn fat_entry_from_raw() {
    assert_eq!(FatEntry::from_raw(0), FatEntry::Free);
    assert_eq!(FatEntry::from_raw(0xFFFF_FFFF), FatEntry::EndOfChain);
    assert_eq!(FatEntry::from_raw(0xFFFF_FFF8), FatEntry::EndOfChain);
    assert_eq!(FatEntry::from_raw(0xFFFF_FFF7), FatEntry::BadCluster);
    assert_eq!(FatEntry::from_raw(2), FatEntry::Cluster(2));
    assert_eq!(FatEntry::from_raw(100), FatEntry::Cluster(100));
    assert_eq!(
        FatEntry::from_raw(0xFFFF_FFF0),
        FatEntry::Reserved(0xFFFF_FFF0)
    );
}

#[test]
fn walk_simple_chain() {
    // Simulate FAT: 2 -> 3 -> 4 -> EOC
    let fat = |cluster: u32| -> io::Result<FatEntry> {
        match cluster {
            2 => Ok(FatEntry::Cluster(3)),
            3 => Ok(FatEntry::Cluster(4)),
            4 => Ok(FatEntry::EndOfChain),
            _ => Ok(FatEntry::Free),
        }
    };

    let chain = walk_cluster_chain_with_limit(2, None, fat).unwrap();
    assert_eq!(chain, vec![2, 3, 4]);
}

#[test]
fn walk_single_cluster_chain() {
    // Single cluster: 5 -> EOC
    let fat = |cluster: u32| -> io::Result<FatEntry> {
        match cluster {
            5 => Ok(FatEntry::EndOfChain),
            _ => Ok(FatEntry::Free),
        }
    };

    let chain = walk_cluster_chain_with_limit(5, None, fat).unwrap();
    assert_eq!(chain, vec![5]);
}

#[test]
fn walk_empty_chain() {
    let fat = |_cluster: u32| -> io::Result<FatEntry> { Ok(FatEntry::Free) };

    let chain = walk_cluster_chain_with_limit(0, None, fat).unwrap();
    assert!(chain.is_empty());
}

#[test]
fn walk_cycle_detected() {
    // Cycle: 2 -> 3 -> 2
    let fat = |cluster: u32| -> io::Result<FatEntry> {
        match cluster {
            2 => Ok(FatEntry::Cluster(3)),
            3 => Ok(FatEntry::Cluster(2)),
            _ => Ok(FatEntry::Free),
        }
    };

    let result = walk_cluster_chain_with_limit(2, None, fat);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("cycle"));
}

#[test]
fn walk_unexpected_free_cluster_errors() {
    let fat = |cluster: u32| -> io::Result<FatEntry> {
        match cluster {
            2 => Ok(FatEntry::Cluster(3)),
            3 => Ok(FatEntry::Free),
            _ => Ok(FatEntry::Free),
        }
    };

    let result = walk_cluster_chain_with_limit(2, None, fat);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("unexpected free cluster"));
}

#[test]
fn walk_bad_cluster_errors_instead_of_treating_it_as_end() {
    let result = walk_cluster_chain_with_limit(2, None, |_cluster| Ok(FatEntry::BadCluster));
    let error = result.unwrap_err();
    assert!(error.to_string().contains("bad cluster"));
}

#[test]
fn walk_chain_limit_errors() {
    let fat = |cluster: u32| -> io::Result<FatEntry> { Ok(FatEntry::Cluster(cluster + 1)) };

    let result = walk_cluster_chain_with_limit(2, Some(2), fat);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("declared cluster count"));
}

#[test]
fn fat_reader_entry_offset() {
    let reader = FatReader::new(24 * 512, 512);
    assert_eq!(reader.entry_offset(0), 24 * 512);
    assert_eq!(reader.entry_offset(2), 24 * 512 + 8);
    assert_eq!(reader.entry_offset(100), 24 * 512 + 400);
}
fn walk_cluster_chain_with_limit(
    start: u32,
    limit: Option<usize>,
    read: impl Fn(u32) -> std::io::Result<crate::fat::FatEntry>,
) -> std::io::Result<Vec<u32>> {
    let mut clusters = Vec::new();
    crate::fat::visit_cluster_chain(
        start,
        limit,
        &mut evidence_core::filesystem::CatalogMemory::new(&mut |_| Ok(()), &mut |_| Ok(None)),
        read,
        |cluster, _| {
            clusters.push(cluster);
            Ok(())
        },
    )?;
    Ok(clusters)
}

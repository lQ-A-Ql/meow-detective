use super::*;

#[test]
fn linux_artifact_summary_serializes_camel_case() {
    let dto = LinuxArtifactSummaryDto {
        result: None,
        status: AnalysisParseStatusDto::Parsed,
        journal_count: 1,
        text_log_count: 15,
        login_count: 2,
        bash_command_count: 3,
        apt_event_count: 4,
        cron_job_count: 5,
        sudo_event_count: 6,
        system_config_count: 7,
        web_site_count: 8,
        web_access_log_count: 9,
        web_error_log_count: 10,
        web_finding_count: 11,
        mysql_config_count: 12,
        mysql_log_count: 13,
        mysql_finding_count: 14,
        total_count: 120,
        truncated: true,
        coverage_ratio: 0.75,
        journal_entries: vec![LinuxJournalEntryDto {
            identity: None,
            artifact_id: "artifact-1".to_string(),
            file_id: "file-1".to_string(),
            source_path: "/var/log/journal/x.journal".to_string(),
            timestamp: Some("2026-01-01T00:00:00Z".to_string()),
            message: Some("boot".to_string()),
            cmdline: None,
            boot_id: None,
            message_id: None,
            executable: None,
            systemd_unit: None,
            hostname: None,
            syslog_identifier: None,
            transport: None,
            machine_id: None,
            cgroup: None,
            invocation_id: None,
            pid: Some(42),
            uid: None,
            priority: None,
            log_kind: Some("journald".to_string()),
        }],
        login_records: Vec::new(),
        bash_commands: Vec::new(),
        apt_events: Vec::new(),
        cron_jobs: Vec::new(),
        sudo_events: Vec::new(),
        system_configs: vec![LinuxSystemConfigDto {
            identity: None,
            artifact_id: "artifact-config".to_string(),
            file_id: "file-config".to_string(),
            evidence_ref: None,
            source_path: "/etc/passwd".to_string(),
            config_kind: "passwdAccount".to_string(),
            line: String::new(),
            line_number: 0,
            key: None,
            value: None,
            username: Some("root".to_string()),
            uid: Some(0),
            gid: Some(0),
            home: Some("/root".to_string()),
            shell: Some("/bin/bash".to_string()),
            name: None,
            description: None,
            state: None,
            enabled: None,
            masked: None,
            static_unit: None,
            unit_file: None,
            exec_start: Vec::new(),
            exec_stop: Vec::new(),
            user: None,
            group: None,
            working_directory: None,
            restart: None,
            wanted_by: Vec::new(),
            required_by: Vec::new(),
            enablement_symlink: None,
        }],
        web_sites: vec![LinuxWebSiteDto {
            identity: None,
            artifact_id: "artifact-web-site".to_string(),
            file_id: "file-nginx".to_string(),
            source_path: "/etc/nginx/nginx.conf".to_string(),
            server_kind: "nginx".to_string(),
            site_name: "nginx server line 1".to_string(),
            hostnames: vec!["example.com".to_string()],
            listen: vec!["80".to_string()],
            document_roots: vec!["/var/www/html".to_string()],
            access_logs: vec!["/var/log/nginx/access.log".to_string()],
            error_logs: vec!["/var/log/nginx/error.log".to_string()],
            line_number: 1,
        }],
        web_access_logs: vec![LinuxWebAccessLogDto {
            identity: None,
            artifact_id: "artifact-web-access".to_string(),
            file_id: "file-access".to_string(),
            source_path: "/var/log/nginx/access.log".to_string(),
            client_ip: "192.0.2.10".to_string(),
            vhost: None,
            timestamp: Some("2026-01-01T00:00:00Z".to_string()),
            method: "GET".to_string(),
            uri: "/".to_string(),
            protocol: "HTTP/1.1".to_string(),
            status: 200,
            response_bytes: Some(42),
            referer: None,
            user_agent: Some("curl".to_string()),
            line_number: 1,
        }],
        web_error_logs: vec![LinuxWebErrorLogDto {
            identity: None,
            artifact_id: "artifact-web-error".to_string(),
            file_id: "file-error".to_string(),
            source_path: "/var/log/nginx/error.log".to_string(),
            timestamp: Some("2026/01/01 00:00:00".to_string()),
            severity: Some("error".to_string()),
            message: "connect failed".to_string(),
            line_number: 1,
        }],
        web_findings: vec![LinuxWebFindingDto {
            identity: None,
            artifact_id: "artifact-web-finding".to_string(),
            file_id: "file-access".to_string(),
            source_path: "/var/log/nginx/access.log".to_string(),
            finding_kind: "sqlInjection".to_string(),
            severity: "high".to_string(),
            confidence: 0.9,
            evidence: "GET /?id=1 UNION SELECT".to_string(),
            client_ip: Some("192.0.2.10".to_string()),
            uri: Some("/?id=1".to_string()),
            timestamp: Some("2026-01-01T00:00:00Z".to_string()),
            line_number: 1,
        }],
        mysql_configs: vec![LinuxMysqlConfigDto {
            identity: None,
            artifact_id: "artifact-mysql-config".to_string(),
            file_id: "file-mycnf".to_string(),
            source_path: "/etc/mysql/my.cnf".to_string(),
            section: Some("mysqld".to_string()),
            key: "bind-address".to_string(),
            value: "0.0.0.0".to_string(),
            line_number: 2,
        }],
        mysql_logs: vec![LinuxMysqlLogEntryDto {
            identity: None,
            artifact_id: "artifact-mysql-log".to_string(),
            file_id: "file-mysql-log".to_string(),
            source_path: "/var/log/mysql/error.log".to_string(),
            timestamp: Some("2026-01-01T00:00:00Z".to_string()),
            severity: Some("warning".to_string()),
            thread_id: Some("8".to_string()),
            message: "Access denied for user".to_string(),
            line_number: 1,
        }],
        mysql_findings: vec![LinuxMysqlFindingDto {
            identity: None,
            artifact_id: "artifact-mysql-finding".to_string(),
            file_id: "file-mycnf".to_string(),
            source_path: "/etc/mysql/my.cnf".to_string(),
            finding_kind: "bindAddressAny".to_string(),
            severity: "medium".to_string(),
            confidence: 0.86,
            evidence: "bind-address=0.0.0.0".to_string(),
            line_number: 2,
        }],
        generated_at: "2026-01-01T00:00:00Z".to_string(),
        warnings: Vec::new(),
        coverage_notes: vec![
            "Structured output coverage is 1 of 2 Linux artifact candidate source(s).".to_string(),
        ],
        system_info: Some(LinuxSystemInfoDto {
            os_pretty_name: Some("CentOS Stream 9".to_string()),
            os_id: Some("centos".to_string()),
            os_version_id: Some("9".to_string()),
            hostname: Some("forensic-host".to_string()),
            account_count: 3,
            user_account_count: 1,
            locked_account_count: 2,
            kernel_versions: vec!["5.14.0-427.el9.x86_64".to_string()],
            accounts: vec![LinuxAccountDto {
                username: "root".to_string(),
                uid: Some(0),
                gid: Some(0),
                home: Some("/root".to_string()),
                shell: Some("/bin/bash".to_string()),
                locked: Some(false),
                has_password: Some(true),
            }],
        }),
    };

    let value = serde_json::to_value(dto).unwrap();

    assert_eq!(value["journalCount"], 1);
    assert_eq!(value["textLogCount"], 15);
    assert_eq!(value["bashCommandCount"], 3);
    assert_eq!(value["sudoEventCount"], 6);
    assert_eq!(value["systemConfigCount"], 7);
    assert_eq!(value["webSiteCount"], 8);
    assert_eq!(value["webAccessLogCount"], 9);
    assert_eq!(value["webErrorLogCount"], 10);
    assert_eq!(value["webFindingCount"], 11);
    assert_eq!(value["mysqlConfigCount"], 12);
    assert_eq!(value["mysqlLogCount"], 13);
    assert_eq!(value["mysqlFindingCount"], 14);
    assert_eq!(value["totalCount"], 120);
    assert_eq!(value["truncated"], true);
    assert!((value["coverageRatio"].as_f64().unwrap() - 0.75).abs() < 0.000_001);
    assert_eq!(value["journalEntries"][0]["artifactId"], "artifact-1");
    assert_eq!(value["journalEntries"][0]["pid"], 42);
    assert_eq!(value["journalEntries"][0]["logKind"], "journald");
    assert_eq!(value["systemConfigs"][0]["configKind"], "passwdAccount");
    assert_eq!(value["systemConfigs"][0]["username"], "root");
    assert_eq!(value["webSites"][0]["serverKind"], "nginx");
    assert_eq!(value["webAccessLogs"][0]["clientIp"], "192.0.2.10");
    assert_eq!(value["webFindings"][0]["findingKind"], "sqlInjection");
    assert_eq!(value["mysqlConfigs"][0]["key"], "bind-address");
    assert_eq!(value["mysqlLogs"][0]["threadId"], "8");
    assert_eq!(value["mysqlFindings"][0]["findingKind"], "bindAddressAny");
    assert!(value["journalEntries"][0].get("executable").is_none());
    assert!(value.get("coverage_ratio").is_none());
    assert!(value.get("journal_count").is_none());
    assert_eq!(value["systemInfo"]["osPrettyName"], "CentOS Stream 9");
    assert_eq!(value["systemInfo"]["osId"], "centos");
    assert_eq!(value["systemInfo"]["osVersionId"], "9");
    assert_eq!(value["systemInfo"]["hostname"], "forensic-host");
    assert_eq!(value["systemInfo"]["accountCount"], 3);
    assert_eq!(value["systemInfo"]["userAccountCount"], 1);
    assert_eq!(value["systemInfo"]["lockedAccountCount"], 2);
    assert_eq!(
        value["systemInfo"]["kernelVersions"][0],
        "5.14.0-427.el9.x86_64"
    );
    assert_eq!(value["systemInfo"]["accounts"][0]["username"], "root");
    assert_eq!(value["systemInfo"]["accounts"][0]["uid"], 0);
    assert_eq!(value["systemInfo"]["accounts"][0]["hasPassword"], true);
    assert_eq!(
        value["coverageNotes"][0],
        "Structured output coverage is 1 of 2 Linux artifact candidate source(s)."
    );
}

#[test]
fn linux_system_info_omits_none_fields() {
    let dto = LinuxSystemInfoDto {
        os_pretty_name: None,
        os_id: Some("debian".to_string()),
        os_version_id: None,
        hostname: None,
        account_count: 0,
        user_account_count: 0,
        locked_account_count: 0,
        kernel_versions: Vec::new(),
        accounts: Vec::new(),
    };

    let value = serde_json::to_value(dto).unwrap();

    assert_eq!(value["osId"], "debian");
    assert_eq!(value["accountCount"], 0);
    assert_eq!(value["kernelVersions"], serde_json::json!([]));
    assert_eq!(value["accounts"], serde_json::json!([]));
    assert!(value.get("osPrettyName").is_none());
    assert!(value.get("osVersionId").is_none());
    assert!(value.get("hostname").is_none());
}

#[test]
fn linux_account_omits_none_fields() {
    let dto = LinuxAccountDto {
        username: "daemon".to_string(),
        uid: Some(1),
        gid: None,
        home: None,
        shell: None,
        locked: Some(true),
        has_password: None,
    };

    let value = serde_json::to_value(dto).unwrap();

    assert_eq!(value["username"], "daemon");
    assert_eq!(value["uid"], 1);
    assert_eq!(value["locked"], true);
    assert!(value.get("gid").is_none());
    assert!(value.get("home").is_none());
    assert!(value.get("shell").is_none());
    assert!(value.get("hasPassword").is_none());
}

#[test]
fn linux_journal_entry_omits_log_kind_when_none() {
    let dto = LinuxJournalEntryDto {
        identity: None,
        artifact_id: "artifact-3".to_string(),
        file_id: "file-3".to_string(),
        source_path: "/var/log/syslog".to_string(),
        timestamp: None,
        message: Some("line".to_string()),
        cmdline: None,
        boot_id: None,
        message_id: None,
        executable: None,
        systemd_unit: None,
        hostname: None,
        syslog_identifier: None,
        transport: None,
        machine_id: None,
        cgroup: None,
        invocation_id: None,
        pid: None,
        uid: None,
        priority: None,
        log_kind: None,
    };

    let value = serde_json::to_value(dto).unwrap();

    assert_eq!(value["artifactId"], "artifact-3");
    assert!(value.get("logKind").is_none());
}

#[test]
fn linux_sudo_event_omits_optional_fields_when_none() {
    let dto = LinuxSudoEventDto {
        identity: None,
        artifact_id: "artifact-2".to_string(),
        file_id: "file-2".to_string(),
        source_path: "/var/log/auth.log".to_string(),
        user: "alice".to_string(),
        target_user: None,
        command: "apt update".to_string(),
        working_directory: None,
        terminal: None,
        success: true,
        timestamp: None,
    };

    let value = serde_json::to_value(dto).unwrap();

    assert_eq!(value["success"], true);
    assert!(value.get("targetUser").is_none());
    assert!(value.get("workingDirectory").is_none());
    assert!(value.get("terminal").is_none());
    assert!(value.get("timestamp").is_none());
}

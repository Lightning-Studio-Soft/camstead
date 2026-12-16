# Adds the Matter app extension (ios/Matter, ADR 0102) to
# Runner.xcodeproj, and to Runner the channel that starts Apple's pairing
# sheet (Runner/MatterPairing.swift) with the hand-off files both share.
# MatterSupport is weak-linked in Runner, which still runs on iOS 15. Run
# once on the Mac, on this tree's project file (not one CocoaPods has
# edited), with CocoaPods' xcodeproj gem:
#   GEM_HOME=/opt/homebrew/Cellar/cocoapods/<v>/libexec \
#     /opt/homebrew/opt/ruby/bin/ruby tool/add_matter_extension.rb
require 'xcodeproj'

# The target, module and product are CamsteadMatter: a module named Matter
# would clash with Apple's Matter framework, which MatterSupport imports
# ("circular dependency between modules 'Matter' and 'MatterSupport'").
NAME = 'CamsteadMatter'
DIR = 'Matter'
path = File.expand_path('../ios/Runner.xcodeproj', __dir__)
project = Xcodeproj::Project.open(path)
abort "#{NAME} is already there" if project.targets.any? { |t| t.name == NAME }
runner = project.targets.find { |t| t.name == 'Runner' }

target = project.new_target(:app_extension, NAME, :ios, '16.1', nil, :swift)
# Swift links Foundation itself; xcodeproj would pin it to one SDK's path.
target.frameworks_build_phase.files.to_a.each do |file|
  ref = file.file_ref
  file.remove_from_project
  ref.remove_from_project
end
frameworks = project.main_group.children.find { |g| g.display_name == 'Frameworks' }
frameworks&.remove_from_project if frameworks&.recursive_children&.none? { |c| c.is_a?(Xcodeproj::Project::Object::PBXFileReference) }
group = project.main_group.new_group(DIR, DIR)
# Both targets: the hand-off (target, outcome, keychain) and the payload.
shared = %w[MatterHandoff.swift MatterPayload.swift].map { |f| group.new_reference(f) }
target.add_file_references(shared)
runner.add_file_references(shared)
%w[MatterRequestHandler.swift HubLink.swift MatterBrowse.swift].each do |f|
  target.add_file_references([group.new_reference(f)])
end
group.new_reference('Info.plist')
group.new_reference("#{DIR}.entitlements")

runner_group = project.main_group.children.find { |g| g.display_name == 'Runner' }
runner.add_file_references([runner_group.new_reference('MatterPairing.swift')])

xcconfigs = project.files.select { |f| f.path =~ %r{Flutter/(Debug|Release)\.xcconfig\z} }
target.build_configurations.each do |config|
  release = config.name != 'Debug'
  config.base_configuration_reference =
    xcconfigs.find { |f| f.path.end_with?(release ? 'Release.xcconfig' : 'Debug.xcconfig') }
  s = config.build_settings
  s['PRODUCT_BUNDLE_IDENTIFIER'] = 'com.mycamstead.app.Matter'
  s['PRODUCT_NAME'] = '$(TARGET_NAME)'
  s['INFOPLIST_FILE'] = "#{DIR}/Info.plist"
  s['GENERATE_INFOPLIST_FILE'] = 'NO'
  s['CODE_SIGN_ENTITLEMENTS'] = "#{DIR}/#{DIR}.entitlements"
  s['CODE_SIGN_STYLE'] = 'Automatic'
  s['DEVELOPMENT_TEAM'] = '365XF65394'
  s['IPHONEOS_DEPLOYMENT_TARGET'] = '16.1'
  s['SWIFT_VERSION'] = '5.0'
  s['TARGETED_DEVICE_FAMILY'] = '1,2'
  s['SKIP_INSTALL'] = 'YES'
  s['LD_RUNPATH_SEARCH_PATHS'] =
    ['$(inherited)', '@executable_path/Frameworks', '@executable_path/../../Frameworks']
end

# MatterSupport is iOS 16.1+: weak, so iOS 15 still launches the app.
runner.build_configurations.each do |config|
  flags = Array(config.build_settings['OTHER_LDFLAGS'] || ['$(inherited)'])
  flags += ['-weak_framework', 'MatterSupport'] unless flags.include?('MatterSupport')
  config.build_settings['OTHER_LDFLAGS'] = flags
end

runner.add_dependency(target)
embed = runner.copy_files_build_phases.find { |p| p.name == 'Embed Foundation Extensions' }
abort 'no Embed Foundation Extensions phase (add NotificationService first)' unless embed
embed.add_file_reference(target.product_reference, true)
  .settings = { 'ATTRIBUTES' => ['RemoveHeadersOnCopy'] }

attributes = project.root_object.attributes['TargetAttributes'] ||= {}
attributes[target.uuid] = { 'CreatedOnToolsVersion' => '27.1', 'DevelopmentTeam' => '365XF65394' }
project.save
puts "added #{NAME}"

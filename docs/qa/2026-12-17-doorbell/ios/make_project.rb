# A throwaway Xcode project with the UI tests (DoorbellUI.swift, and the alerts
# QA's AlertsUI.swift for pairing taps) and no app of its own, so running it
# never reinstalls Camstead.
#   ruby make_project.rb <dir>   (CocoaPods' Ruby: app/agent-notes/builds-and-release.md "Traps: the Mac and Xcode")
require 'xcodeproj'

dir = ARGV.fetch(0)
project = Xcodeproj::Project.new(File.join(dir, 'Doorbell.xcodeproj'))
target = project.new_target(:ui_test_bundle, 'DoorbellUITests', :ios, '15.0', nil, :swift)
files = [File.expand_path('DoorbellUI.swift', __dir__),
         File.expand_path('../../2026-12-13-alerts/ui/AlertsUI.swift', __dir__)]
target.add_file_references(files.map { |f| project.main_group.new_reference(f) })
target.build_configurations.each do |config|
  s = config.build_settings
  s['PRODUCT_BUNDLE_IDENTIFIER'] = 'com.mycamstead.qa.DoorbellUITests'
  s['GENERATE_INFOPLIST_FILE'] = 'YES'
  s['SWIFT_VERSION'] = '5.0'
  s['CODE_SIGN_STYLE'] = 'Manual'
  s['CODE_SIGN_IDENTITY'] = '-'
end
project.save
scheme = Xcodeproj::XCScheme.new
scheme.add_build_target(target)
scheme.add_test_target(target)
scheme.save_as(project.path, 'DoorbellUITests', true)
puts project.path

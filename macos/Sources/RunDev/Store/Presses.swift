// The async work behind each press, as closures a view hands to AsyncPress, AsyncIconButton or
// AsyncPillButton. Views never write `await` (the Press guard); the work lives here.
import Foundation

extension AppStore {
    func press(_ action: String, _ service: ServiceItem) -> () async -> Void {
        { [weak self] in await self?.serviceAction(action, service) }
    }

    func pressDiagnose(_ service: ServiceItem) -> () async -> Void {
        { [weak self] in await self?.diagnose(service) }
    }

    func pressProject(_ action: String, _ project: String) -> () async -> Void {
        { [weak self] in await self?.projectAction(action, project) }
    }

    func pressDeploy(_ serviceID: String) -> () async -> Void {
        { [weak self] in await self?.deployPress(serviceID) }
    }

    func pressSave() -> () async -> Void {
        { [weak self] in await self?.saveSheet() }
    }

    func pressCheckUpdate() -> () async -> Void {
        { [weak self] in await self?.about.check(force: true) }
    }
}

extension AppStore {
    /// Starts a press from a menu entry, whose action is synchronous.
    func launch(_ work: @escaping () async -> Void) {
        Task { await work() }
    }
}
